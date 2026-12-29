# Banc build plan

This document is the specification: what Banc must do. What is left to build, in what order and by whom, is in [`ROADMAP.md`](ROADMAP.md).

Context: Banc is an internal tool for a company's salaried editors and colorists, on company machines. Every machine has DaVinci Resolve Studio.

## 1. The product on one page

### What the user experiences

1. The admin creates an invitation. They get a link and a key to copy.
2. The editor clicks the link. A page gives the installer for their computer and copies the invitation. Banc, once installed, shows the team and does the rest with one button (the link, or the URL and the key, can also be pasted). Banc asks once for the workstation's administrator password and, on a Mac, for file access permissions.
3. Banc checks the workstation: Resolve version, plugins, fonts, LUTs, DCTLs, Fusion templates, presets, Banc volume, shared project library. It fixes on its own whatever it can.
4. The editor sees the list of projects and opens one. Banc fetches what is needed, then opens Resolve on it.
5. From then on they work in Resolve as usual. Everything they add to the project (rushes, music dragged into the timeline, graphics, renders) becomes available to the others without them thinking about it.

### Core principle

A Banc project is meant to be shared. Everything that enters a project is published, however it got there. Banc adapts to the way people work in Resolve and catches up behind them.

### Roles

- **Workstation**: editor, colorist or camera assistant.
- **Depot**: the NAS. Keeps a copy of everything that is published. Docker or Linux binary, no interface.
- **Render** (optional): a machine dedicated to renders. The product works without it.
- **Server**: on the VPS. API, web admin, iroh relay, file cache, coordination, PostgreSQL for collaboration.

A user also has a person role: admin, editor, colorist, camera assistant. It sets what they can do and what their workstation downloads.

### What Banc does not do (on purpose)

- No activity while Resolve is closed, apart from actions the user asked for and transfers in progress.
- No virtual disk with a driver. A real local volume, at the same path everywhere.
- No plugin license activation. Banc installs, checks presence, and reports.
- No automatic deletion of published files.
- No guest in a project. The one exception, decided 2026-12-25: a link lets someone without an account watch one export in a browser, and nothing else ([details](server.md#links-to-watch-an-export)).

## 2. Architecture

```
                    VPS (only exposed point, port 443)
          ┌──────────────────────────────────────────────┐
          │ banc-server                                  │
          │   HTTPS API, web admin, coordination         │
          │   iroh relay                                 │
          │   file cache (quota + expiry)                │
          │   PostgreSQL tunnel endpoint                 │
          │ PostgreSQL 18 (private Docker network)       │
          │ SQLite + PostgreSQL backups -> depot         │
          └──────────────────────┬───────────────────────┘
                                 │ outbound connections, iroh (QUIC)
      ┌──────────────┬───────────┼──────────────┬─────────────────┐
┌─────┴─────┐ ┌──────┴────┐ ┌────┴──────┐ ┌─────┴───────┐  ┌──────┴──────┐
│ Mac       │ │ Windows   │ │ Linux     │ │ render      │  │ NAS depot   │
│ station   │ │ station   │ │ station   │ │ (optional)  │  │             │
└───────────┘ └───────────┘ └───────────┘ └─────────────┘  └─────────────┘
   Machines talk to each other directly whenever possible (same LAN or
   successful NAT traversal), otherwise through the VPS relay.
```

### Transport

iroh 1.x connects two machines identified by their public key, directly or through a relay, without a VPN. Files are identified by their BLAKE3 hash and verified during the transfer.

### VPS exposure

- One domain name, port 443, a Let's Encrypt certificate.
- The HTTPS API and the iroh relay share TCP port 443 and one HTTP port in the container. TLS is terminated in front of it, by the hosting platform or by Caddy (`packaging/server/README.md`).
- The server's own iroh endpoint uses UDP, with no published port: links start through the relay, then become direct by NAT traversal (`docs/server.md`). Agents that cannot reach it directly stay on the relay.
- PostgreSQL listens on a private Docker network, with no published port.

If the VPS is down, coordination and collaboration stop. That is accepted: a project cannot be edited without a connection to the server. Files already present stay on the workstation, and publications go out when the server comes back.

### Local network

Agents on the same LAN find each other through iroh's local discovery and exchange files without going through the Internet.

### Identity and security

- Each machine has an Ed25519 key, which is its iroh identifier. The private key stays on the machine: in the OS keychain on Windows, in a file only root can read on macOS and Linux.
- Invitation: 32-byte token, single use, valid 7 days, carries the role.
- The link leads to a static page, `https://…/Banc/#u=SERVER&k=TOKEN&a=FINGERPRINT`. The invitation is in the fragment, which a browser never sends. The page is hosted with the installers and never by a Banc server, which could otherwise hand out another installer. `banc://join?…` holds the same values and opens Banc.
- A machine only accepts iroh connections from public keys declared for the team. Revoking a machine removes it from the list and cuts its tunnels.
- Admin accounts: argon2id, optional TOTP.
- The PostgreSQL password is generated at install time. Resolve's default pair (`postgres` / `DaVinci`) is never used.

### The VPS cannot make workstations run anything

The agent runs with admin rights and installs software. A compromised VPS must not be able to take advantage of that.

- **Admin key.** On first setup, the admin's Banc application generates an Ed25519 key pair. The private key stays in the keychain of their workstation. Banc has them write down a recovery code on paper (11 groups of 5 characters, with a checksum). The private key is never sent to the VPS.
- **Signed manifest.** The manifest (Resolve version, packages with their hash and install command, enforced settings) is signed with the admin key. A manifest is published from the admin's Banc application, not from the browser.
- **Fingerprint in the invitation.** The invitation link contains the fingerprint of the admin public key (`a=`). The workstation records it at enrollment. From then on it refuses any manifest whose signature does not match, and any package whose hash is not in a signed manifest.
- **Banc updates.** Signed with a release key kept off the VPS (the developer's machine or a CI secret). The agent refuses an unsigned binary.
- What the VPS controls without a signature: project file lists and access rights. These are data, never executed code.
- It also gives the list of the team, so it could name a machine of its own as a colleague. That machine would reach four ports of `127.0.0.1`, those where Resolve waits for its colleagues, while Resolve has the shared library open, and nothing else ([details](workstation.md#between-the-resolves-of-a-project)).
- Changing the admin key requires an action on every workstation (a new invitation). This is intended.

## 3. Data model

SQLite on the VPS. Phase 1 created `admins`, `admin_sessions`, `team` (the admin public key), `invites`, `machines` and `events` (`migrations/0001_enrollment.sql`). Until `users` exists, a machine carries the user name and person role of its invitation.

- `users`: name, person role, permissions.
- `machines`: name, OS, arch, role, public key, last connection, agent version, detected Resolve version, last report, latency to the VPS.
- `invites`
- `manifests`: content, signature, version. The latest published one applies.
- `packages`, `package_builds`: installable items, one variant per OS and arch.
- `blobs`: BLAKE3 hash, size.
- `blob_locations`: who holds which blob (machine, depot, cache), date of last verification.
- `projects`: name (also the folder, never changes), title shown once renamed, template, members, state (`active`, `archived`).
- `project_files`: relative path, class (`original`, `proxy`, `media`, `export`), current hash, revision number, author, date, state (`present`, `retired`).
- `project_file_revisions`: hash history of a given path.
- `project_versions`: numbered `.drp` exports, used for renders, restoring and archiving.
- `render_jobs`: project, timeline, preset, chosen machine, scheduled time, status, progress, output file.
- `events`: audit log.

### Manifest

```json
{
  "version": 12,
  "resolve": { "edition": "studio", "version": "21.1" },
  "packages": [
    { "id": "boris-continuum", "kind": "ofx", "version": "2025.0", "required": true },
    { "id": "font-inter", "kind": "font", "version": "4.0", "required": true }
  ],
  "volume": { "unix": "/Volumes/Banc", "windows": "B:" },
  "collaboration": { "postgres_version": 18, "local_address": "127.0.0.2" },
  "limits": { "consolidation_ask_above_gb": 5, "free_proxies_after_days": 30 },
  "signature": "..."
}
```

### Package detection rules

`file_exists`, `bundle_version` (Mac), `registry` (Windows), `ofx_bundle`, `font`. No `command`: nothing in the manifest runs something to look for a package. See [the workstation](workstation.md#packages-installed-without-banc).

## 4. The Banc volume and the folder tree

### The same path everywhere

Resolve stores absolute paths. Banc creates a dedicated volume, visible as a disk, with no driver and no kernel extension:

| OS | Path | How Banc creates it |
|---|---|---|
| macOS | `/Volumes/Banc` | APFS volume added to the container of the chosen disk (`diskutil apfs addVolume`). Shares the disk's space, mounts by itself at startup. |
| Linux | `/Volumes/Banc` | Mount point or link to the chosen storage folder. |
| Windows | `B:\` | System-wide persistent drive letter (`HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\DOS Devices`). The letter can be set in the manifest. |

Mac and Linux share the same path. That leaves a single mapping, `/Volumes/Banc` to `B:\`, because Resolve only accepts one Mapped Mount per location. Banc writes it into Resolve's Media Storage preferences (Resolve closed, backup copy before writing).

Confirmed by P1 (`docs/prototypes.md`):

- Creating the APFS volume takes one administrator prompt. It mounts again by itself at startup. Its default owner is `root:admin` with `drwxrwxr-x`, so Banc must set the owner or turn ownership off for editor accounts that are not administrators.
- The `B:` letter takes one administrator prompt and a restart. The system service sees it.
- The Media Storage preferences are two text files per user, `config.dat` (`Site.1.FS.N.Root`, `MappedRoot`) and `.config.data` (`IoFsMount_N`, `IoFsMappedMount_N`), in the user's Resolve preferences folder (section 11). No administrator rights are needed: the session helper writes both, Resolve closed. Excerpts in `docs/prototypes/p1/preferences.md`.
- With the Mapped Mount, the API returns the local form of each path. A project or `.drp` holds each clip's path in the form of the OS that imported it, so both forms coexist.

### Folder tree, created and maintained by Banc

Nobody creates a folder by hand. New projects have these names since 2026-12-26 (lot 8.22). Those made before keep `Rushes`, `Audio`, `Graphics`, `Media` and `Exports` for good: see [the folders of a project](projects.md#the-folders-of-a-project).

```
/Volumes/Banc/<project>/          (B:\<project>\ on Windows)
  01_RUSHES/D03/CAM_A/CARD_01/A001.braw       class original (D03: shoot day 3)
  01_RUSHES/D03/CAM_A/CARD_01/Proxy/A001.mov  class proxy
  02_AUDIO/MUSIC, VOICE, SFX                  class media
  03_GRAPHICS/                                class media
  04_VIDEOS/                                  class media (videos added outside ingest)
  05_EXPORTS/                                 class export
  .banc/                                      local metadata, never published
```

### Settings enforced in every Resolve project

Applied by script at creation, checked at every opening, restored if someone changes them:

- proxies generated in `Proxy` subfolders next to the originals;
- default render destination in `05_EXPORTS/`;
- render cache and gallery stills on the workstation's local disk, outside the Banc volume;
- Fusion renders and "Render in Place" in `04_VIDEOS/`.

## 5. Files

### Four classes, two behaviors

| Class | Content | Distribution | Mutable |
|---|---|---|---|
| `original` | camera rushes | on demand | no |
| `proxy` | proxies | automatic | no |
| `media` | sound, graphics, added videos | automatic | yes, with revisions |
| `export` | renders | automatic for the author, on demand for the others | no |

- **Automatic**: as soon as a file is published, the server notifies the workstations that have the project. They fetch it right away, even with Resolve closed (decided 2026-12-26). A workstation that opens the project later fetches the files on opening.
- **On demand**: the file is available to everyone but only downloaded on request. Main button: "Fetch the originals for this timeline", which only takes the rushes used by the current timeline.
- The person role can change the rule. Example: a colorist automatically receives the originals of the timelines they open.
- One choice per project and per workstation changes this (decided 2026-12-26): **Tout** also brings the rushes and exports by themselves, **Proxys seulement** is the table above and the default, **Rien** keeps nothing here and fetches nothing. Going down frees, with the proofs below.

### Publishing

1. The agent hashes new files (size and date compared with its local index before hashing).
2. It sends the list to the server, which answers with the unknown hashes.
3. The workstation pushes nothing to the VPS. It announces its files, and the other machines come and get them from it over a direct connection: the depot first, and the workstations that have the project open at the same time.
4. The VPS cache only receives a file in two cases: the depot cannot be reached directly from this workstation (offline, or NAT traversal impossible), or the user asks for "Publish and shut down" while the depot is too slow to receive.
5. Class `original`: always sent directly to the depot, never to the cache.
6. Until the depot has confirmed everything, the interface shows what is left to send. Nothing is lost, since the workstation keeps its files.

### Fetching

Peer-to-peer comes first. A direct connection between two machines costs the VPS nothing. A relayed connection or a download from the cache uses its bandwidth.

Sources, in order of preference:

1. a workstation on the same LAN;
2. any machine reachable over a direct connection: running workstations and the depot;
3. the VPS cache, if the file is there;
4. a machine reachable only through the relay. The server does not cache a file on the way: the relay only sees encrypted traffic. The workstation that the depot cannot reach directly sends its proxies and media to the cache instead (decided 2026-12-23, lot 3.9).

Rules:

- **Several sources at once.** Files are spread across all available direct sources, and large files are split into ranges. Each chunk is verified by hash, so mixing sources is safe.
- **Every running workstation serves the others**, even with Resolve closed. It answers a request, with no scan and no watching, so it costs nothing at rest.
- **Upload limits per workstation**, so as not to disturb the person working on it: no limit on the LAN, capped at half the measured outbound upload rate, paused during a render. Adjustable by the admin.
- The agent tests the direct connection before choosing, and switches back to a direct source as soon as one becomes available during a transfer.
- Four files in parallel, resume after interruption.

Option for the depot: opening a UDP port on the NAS's router guarantees direct connections to it in almost every case. This is optional; everything else works without it.

### Modified files (class `media`)

A retouched logo or a replaced piece of music keeps its path but changes content.

- **Detection.** While Resolve is open, and at every publication, the agent compares the size and date of `media` files with its index. A changed file is rehashed and published as a new revision of the same path.
- **Reception.** The other workstations download the revision to a temporary file, then replace the old one in a single step (atomic rename). Then the session helper asks Resolve to reload the clip.
- **Locked file.** On Windows, Resolve may hold the file open and block the replacement. Banc retries when the project closes and shows "logo.png: new version pending" until then.
- **Conflict.** If two people modify the same file without having seen each other's revision, the first publication keeps the path. The second is stored next to it under a derived name (`logo (Paul, 11-11).png`), and both people are notified.
- **History.** All revisions stay in the depot. A revision can be restored from Banc.

### Immutable files (classes `original` and `proxy`)

A file in these classes must never change. If its content differs from the published hash, Banc propagates nothing. It reports possible corruption and offers to restore from the depot.

### Copies and safety of originals

- An original is "safe" when it exists in two verified copies: the workstation that did the ingest, and the depot.
- At that point, and not before, Banc shows "Two verified copies, you can format the card".
- Banc tells the ingest workstation that it holds the second copy and asks it to keep it.
- Freeing a workstation asks for a live proof from a depot for each file at that moment. The depot alone is enough, also for an original (decided 2026-12-26, before that another copy was required): Banc then says that the NAS becomes the only copy. The card is not "safe" any more from then on.
- The admin sees the number of copies of each project in the dashboard.
- A second depot (another disk or another site) can be added later. It enrolls like the first one.

### Deletions

- Removing a clip from the project or deleting a file on a workstation deletes nothing in the depot. The file moves to the `retired` state and is no longer distributed.
- Only the admin deletes blobs, and only those of an archived project. They type its name and sign the list with the admin key: the server alone cannot delete anything on the depot. A content used by another project stays.

### Workstation disk space

- A person offloads a project in one click, and comes back when they want. Banc only frees what the depot proves, file by file, and names what stays.
- A project not opened for 30 days is offered for it.
- An archived project leaves the workstations by itself, with the same proofs, if the admin key signed that permission once. Otherwise each window offers a click.
- Banc never fills the disk: it stops before, and says so.
- An alert warns when a workstation's Banc volume drops below 10% free space.
- The window shows, per project, the space used on this workstation against the total, with "free up space" per project and per class.
- The user chooses the disk that holds the Banc volume when it is created. The whole volume stays on that disk.

### VPS cache

The cache is a fallback, not the normal path. It is used when no direct source exists: workstations switched off and depot unreachable directly, or a network that blocks direct connections.

- Adjustable quota, least requested files evicted first.
- The admin sees, per project and per month, the share of transfers done directly, through the relay and through the cache. This is the indicator to watch for cost.
- Expiry after N days without a request.
- A file is never deleted from the cache until the depot has confirmed it.
- Files of active projects stay in the cache within the quota. Those of archived projects leave as soon as the depot has them.
- The admin sees cache usage and the outbound volume from the VPS over the month.

### Links to watch an export

Decided 2026-12-25, and 2026-12-26 for the direct way. An export that a link shows goes straight from the depot to the browser, with WebRTC, when the two networks allow it ([details](server.md#the-video-straight-from-the-nas)). Otherwise it goes through the VPS, which carries media as a fallback here too.

- Only for exports for which an admin made a link, as long as it is open.
- The file is played as it is, in H.264 or HEVC. No conversion, and other formats are refused when the link is made.
- Directly, the page checks each part against the hash. By the VPS, the VPS does, and passes the file on by verified parts. It keeps none of it, and bounds the number of viewers and the memory.

### NAS depot

- Blobs stored by hash in a folder chosen by the admin. No interface.
- Full integrity check once a month, at low priority.
- Receives the VPS's SQLite and PostgreSQL backups every night, encrypted for the admin key, and keeps some of each day, week and month.

## 6. The life of a project

### Creating a project

1. In Banc, "New project": name, members, project template.
2. The template (defined by the admin) carries resolution, frame rate, color management, proxy format and the enforced settings of section 4.
3. Banc creates the folder tree in the Banc volume and declares it to the server.
4. Banc creates the project in Resolve by script. In the shared library, never in the local database.

### Bringing in a project begun without Banc

1. In Banc, "Add an existing project": the `.drp` that the person exported from Resolve, and a name.
2. Banc creates its project and imports the `.drp` as a new one in the shared library. The first project is never opened, changed or linked.
3. It shows what the whole project uses: what is copied and where, what is missing, what cannot be taken and why. A person agrees.
4. Copies are verified and published, then the clips point at them, with the safeguards of consolidation. The workstation keeps its first files.

### Adding rushes

Anything can be dropped at once on the project (lot 8.7): Banc sorts it into cards, rushes, sound, images and videos, shows where each group goes, and copies once the person agrees ([adding rushes](ingest.md#dropping-anything)).

Or one card, with the "Add rushes" button in Banc:

1. Choice of source (card, disk, folder), shoot day and camera. Banc files them under `01_RUSHES/D03/CAM_A/CARD_01/`, one folder per card, whose number it chooses (decided 2026-12-24), keeping the card's original structure.
2. Copy verified by hash. The card is never modified. A report is kept in `.banc/`.
3. Originals sent to the depot.
4. Clips imported into the open project by script, into bins by day, camera and card, without a click ([once for the whole team](ingest.md#once-for-the-whole-team)).
5. Proxy generation (see below) and publication, on a click.
6. "Two verified copies" message once the depot has confirmed everything.

Someone who copies rushes by hand into the Banc volume, or imports them from an external disk, is caught by consolidation.

### Proxies

- Where they are generated, chosen by the admin per project: the ingesting workstation (default), or a render machine if there is one.
- Tool: Resolve's render queue, one temporary timeline and one job per clip. It reads every format Resolve reads, on the three systems.
- **When**: on a person's click, "maintenant" only (decided 2026-12-23). "À la fermeture du projet" would mean opening again a project that the person just closed.
- A proxy is rendered in `.banc/`, compared with its original, then only gets its place in `Proxy/`. The jobs, the render settings and the target folder of the person are left as they were.
- Proxy-to-original link: automatic when the proxy is in the `Proxy` subfolder with the same name, confirmed by P2, also on a workstation that has never had the originals. Fallback: `MediaPoolItem.LinkProxyMedia`.
- Proxy format set in the project template, DNxHR LB in `.mov` by default. It must be readable and generatable on all three OSes.

### Automatic consolidation

It catches any file that entered the project by another route, for example music dragged from Downloads into the timeline.

1. **When.** Only while Resolve is open on a Banc project. New clips come with the one observation of Resolve a minute (decided 2026-12-23, instead of a trigger on the clip count and a pass every 5 minutes).
2. **What.** The session helper reads the path of the clips added since the last pass (`GetClipProperty("File Path")`). It never walks the whole project again; it keeps an index of clips already seen.
3. **Copy.** A clip outside the Banc volume is copied into the project: `02_AUDIO/` for sound, `03_GRAPHICS/` for images, `04_VIDEOS/` for videos.
4. **Replacement.** Banc points the clip at the copy (`MediaPoolItem.ReplaceClip`). The timeline does not move.
5. **Publication** as class `media`, hence automatic distribution.

Safeguards:

- Consolidation runs on the workstation of the person who imported the file. That person holds the bin, so the replacement does not run into someone else's lock.
- If the replacement fails (locked bin), Banc retries later and the file is published anyway.
- Above a threshold (5 GB by default), Banc asks before copying.
- Two different files with the same name: the second is renamed.
- A file already in the folder of this project is published without a copy. One in the folder of another project is copied: a colleague may not have that project.
- A camera format, an image sequence, a file of an unknown type and a clip with a proxy or synchronized sound are left where they are, and listed.
- After one replacement that changed a timeline, Banc puts the clip back and stops replacing on this version of Resolve. The files are still published.

## 7. Shared projects in Resolve

Every project lives in the shared PostgreSQL database, opened with Resolve's native collaboration and reachable without a VPN. There is no second mode (decided 2026-12-22: reservation mode, one editor at a time in the local database, was dropped).

- Banc only sees the projects of the shared database. It never lists, reads or publishes a project of the local database.
- Several people work in a project at once. Resolve locks what each one is editing (bin, timeline, clip) and shows the others' changes. Banc adds no lock of its own.
- Banc exports a numbered `.drp` version when a project closes, for renders, restoring and archiving.

**On the VPS**

- PostgreSQL 18 in Docker (the version bundled with Resolve 21.1's Project Server, which accepts network libraries from PostgreSQL 13 onwards).
- Backups in the format of the `elliotmatson/Docker-Davinci-Resolve-Project-Server` project (`.backup`, restorable from Resolve), made and restored by Banc's own scripts (`packaging/server/postgres/`). Frequency: every hour, because all workstations share the same PostgreSQL account and one mistake can affect everything.
- No pgAdmin service.

**The tunnel**

- Resolve's "Add Project Library" window has no port field. Resolve connects on 5432.
- `banc-agent` listens on `127.0.0.2:5432` so as not to get in the way of a local PostgreSQL. Linux and Windows already accept this address. On macOS, the service adds the alias at startup (`ifconfig lo0 alias 127.0.0.2 up`).
- Each connection goes through an iroh stream to the VPS, which connects it to its local PostgreSQL.
- The tunnel is only open while Resolve is running. Its local port listens before, because Resolve tries its last library once, at its very start.

**The Resolves of a project talk to each other**

The database is not enough: with a project open in collaboration on two machines, each Resolve also connects to the other. It listens on every address of its machine, on port 50059 or the next free one up to 50314, and looks for the others at the address from which PostgreSQL sees them. One that cannot be reached closes the project (measured on 2026-12-25, [`resolve-behavior.md`](resolve-behavior.md#several-people-in-one-project)). Through the tunnel, PostgreSQL saw the server's own address for everyone.

- Each workstation has a local address of its own, `127.77.x.y`, which follows from its number in the team. A small relay beside PostgreSQL connects from that address. The workstation cannot choose it.
- On every other workstation, `banc-agent` listens on that address and carries the connection to the Resolve of its owner, directly or through the relay of the VPS.
- Only the four ports where that Resolve is expected, only between machines of the team, and only while Resolve runs with the shared library.
- Without the relay, or with an older agent, the library works as before, for one person at a time in a project, and the window says why.

**Declaring the library in Resolve**, options in order:

1. The API, when the library is already declared: `ProjectManager.GetDatabaseList()` and `SetCurrentDatabase({...})`.
2. Guided mode, once per workstation: Banc shows the four values with a "copy" button per field, to paste once into Network > Add Project Library > Connect.

**Safeguards**

- Before opening a project, Banc checks that the automatically distributed files are present.
- Above 40 ms of latency to the VPS, Banc warns before opening.
- Tunnel down: the interface reports it immediately.

## 8. The Resolve version

- The admin sets in the manifest the version every workstation must have.
- The agent detects the installed version at enrollment, at every connection and every time Resolve starts.
- A workstation without the right version cannot open a project through Banc. Banc shows why, downloads the right installer from the server and runs it. The admin uploads that installer and signs it with its arguments; a person clicks to install it ([the workstation](workstation.md#the-installer-of-resolve), lot 2.2).
- **Version change**, started by the admin:
  1. The admin publishes a manifest with the new version and a switchover date.
  2. All workstations are notified. Each one downloads the installer in advance.
  3. At switchover, Banc asks people to quit Resolve, waits until nobody is connected to the database any more, and lets nobody new in.
  4. Full PostgreSQL backup, sent to the depot. Without its confirmation, the change does not start and the library opens again on its version.
  5. Workstations install the new version. The first updated workstation opens the library, which Resolve upgrades.
  6. Workstations not yet updated stay blocked until they are.
  Each case, and what a server that lies can do, is in [the server](server.md#changing-the-version-of-resolve) (lot 5.5).
- **Compatibility check.** After every Resolve version change, the agent checks that the preference files it writes still have the expected format. If not, it writes nothing, switches to guided mode (the user makes the setting once) and notifies the admin.

## 9. Rendering

A render machine is a bonus. Everything works without one.

- **Intercepted local render.** While Resolve is open, the session helper follows the render queue (`GetRenderJobList`, `GetRenderJobStatus`). When a render finishes, Banc publishes the file as class `export` with the timeline, author and date, and notifies the team. A render made outside `05_EXPORTS/` is copied there. Renders in several files are listed, not copied (lot 6.1).
- **Deferred render.** "Render later" queues the render on the user's workstation. It starts at a chosen time, as soon as the workstation is idle: Resolve closed, and nobody at the keyboard for 5 minutes.
- **Delegated render.** A workstation can declare itself available for other people's renders (at night, or when idle). Banc first fetches the timeline's originals there, then starts the render.
- **Dedicated machine**, if there is one: same mechanism, always preferred.
- **Originals first.** Resolve refuses to render from proxies (P2). Before any render, on any machine, Banc fetches the originals of the timeline.
- The render job status is translated in Resolve's interface language (`Terminer`, `Échec` in French). Banc never compares it with an English word.
- Order of choice: free dedicated machine, idle volunteer workstation, otherwise the user's workstation.
- Every machine that renders for others needs the permission of its owner, given on that machine, a dedicated one included: the role comes from the server, so it only sets the order. See [the render queue](render-queue.md).
- A machine only receives a render if it has the right Resolve version and all required packages.
- The version is restored as a temporary project, rendered, then deleted (`renders.py`). Banc closes Resolve only if it started it, and gives the render back if someone needs the machine.
- System notification, and optional webhook (Discord, Slack, ntfy). See [notifications](notifications.md).

## 10. What runs, and when

| Workstation state | Banc activity |
|---|---|
| Resolve closed, nothing requested | One connection to the server and a heartbeat every 5 minutes. The server also says which projects changed: the agent only notes it on a workstation without a project. Nothing else. |
| Resolve closed, and the server has a database | The same, plus a check every 10 seconds whether Resolve has started, to open the PostgreSQL tunnel. Never on a depot. |
| Resolve closed, and a project is on the workstation | The same, plus a check every 30 seconds by the session helper whether Resolve has started, to synchronize. No other polling: the helper waits for the news that the service gets. |
| Resolve closed, and the server says that a project changed, or the connection to it came back | One synchronization, tried again a few times for some minutes if something could not come, then back to rest. |
| Files that this workstation does not keep wait for the depot, or for Resolve to close | One try after a minute, then less and less often, up to every 30 minutes, until they went. |
| Wrong version of Resolve, and an installer in the manifest | One download, behind the packages. Then a check every 10 seconds whether Resolve is closed, only once a person clicked, until it is. |
| Another workstation requests a file | Sends the file within the rate limits, then back to rest. |
| Transfer in progress | The transfer, then back to rest. |
| On a depot | Once a night, the backup of the server. Once a month per file, a slow check between the transfers. |
| End of a synchronization, and the server has a cache | If no depot answers directly, the proxies and media it lacks go to the cache, then back to rest. |
| End of a synchronization, and a clip here that nobody in the team read | What the camera wrote in it, read for 10 seconds at most, then back to rest. The next synchronization goes on. |
| Resolve open on a Banc project | PostgreSQL tunnel, consolidation, detection of modified media, render queue tracking, automatic reception of new files. The projects of the workstation are synchronized when Resolve opens, when another workstation changes one, and every 5 minutes. |
| Resolve open, and the tunnel too | The session helper asks Resolve once a minute which project is open, and tells the team. While Resolve renders, it only follows the render. |
| The same, with a shared library | One idle connection to each workstation that has the library open too. It carries what the Resolves send each other. On macOS, one local address per workstation of the team. All of it goes when Resolve closes. |
| The same, and files came into the open project | They come into its Media Pool, one machine of the team at a time, in calls of about 10 seconds, then back to the observation a minute. |
| Resolve just closed | One last synchronization of the projects of the workstation, tried again a few times, for some minutes, if it cannot run. |
| Proxy generation, on a person's click | Resolve is asked every 5 seconds how the render goes, until the last proxy. One bridge call at a time, and the observation a minute goes on between them. |
| A render waits in the queue | The server says so every 5 minutes at most. The session helper looks once whether Resolve is closed and nobody is there. |
| A render of the queue on this machine | Synchronization of the project, Resolve and the render, looked at every 5 seconds. One word to the server a minute. Then Resolve is closed. |
| A change of version of Resolve is planned | One download of the next installer, behind the packages. The server says when the step changes; one timer until the signed date if this clock is behind. |
| A render ended, a file has two versions, or the depot has every rush of a card | The server says so once. The session helper asks what it is, or asks the depot for the proof, at most four times, then shows one notification. |
| The same, and the server has a webhook | One message from the server. If the service cannot be reached, a few more tries within 24 hours, from the server only. |
| A temporary project could not be deleted | A look every 5 minutes whether Resolve is open, until it is deleted. |

Targets at rest: service under 15 MB of RAM, session helper under 10 MB, CPU at 0%.

## 11. Paths per OS

To be checked on a real machine and frozen in `banc-platform`.

| Item | macOS | Windows | Linux |
|---|---|---|---|
| OFX plugins | `/Library/OFX/Plugins` | `C:\Program Files\Common Files\OFX\Plugins` | `/usr/OFX/Plugins` |
| LUT | `/Library/Application Support/Blackmagic Design/DaVinci Resolve/LUT` | `C:\ProgramData\Blackmagic Design\DaVinci Resolve\Support\LUT` | `/opt/resolve/LUT` or `~/.local/share/DaVinciResolve/LUT` |
| Fusion templates | `~/Library/Application Support/Blackmagic Design/DaVinci Resolve/Fusion/Templates` | `%APPDATA%\Blackmagic Design\DaVinci Resolve\Support\Fusion\Templates` | `~/.local/share/DaVinciResolve/Fusion/Templates` |
| Scripts | `/Library/Application Support/Blackmagic Design/DaVinci Resolve/Fusion/Scripts` | `%PROGRAMDATA%\Blackmagic Design\DaVinci Resolve\Fusion\Scripts` | `/opt/resolve/Fusion/Scripts` |
| Resolve preferences (Media Storage) | `~/Library/Preferences/Blackmagic Design/DaVinci Resolve/` (`config.dat`, `.config.data`) | `%APPDATA%\Blackmagic Design\DaVinci Resolve\Preferences\` (same files) | not checked |
| Scripting API | `/Library/Application Support/Blackmagic Design/DaVinci Resolve/Developer/Scripting/Modules` | `%PROGRAMDATA%\Blackmagic Design\DaVinci Resolve\Support\Developer\Scripting\Modules` | `/opt/resolve/Developer/Scripting/Modules` |

The `README.txt` in the `Developer/Scripting` folder of the installed version is authoritative.

## 12. What is assumed about Resolve

The plan no longer has prototypes (decided 2026-12-22). P1 and P2 were run, and their answers stay in `docs/prototypes.md`. For the rest, Banc takes the most documented route, checks the result every time, and has a fallback that loses nothing.

| Subject | Choice | If it does not work |
|---|---|---|
| Python for the bridge | Any Python 3 that loads `fusionscript`; 3.12 and 3.14 did. Scripts keep to 3.7 syntax. | "Python missing" in the window; the admin adds Python to the manifest |
| Replacing a clip used in a timeline | `ReplaceClip`, comparing the timeline before and after | Point back at the original path, stop replacing on this Resolve version; the file is published anyway |
| A new clip gets what the camera wrote in it | `SetMetadata`, only on the fields that `GetMetadata` gives empty | The field stays empty. Nothing of Banc relies on it |
| A clip made from a camera proxy gets its original | `LinkFullResolutionMedia` (Resolve 20), otherwise `ReplaceClip` then `LinkProxyMedia`, comparing length, rate, start, and every timeline before and after | The clip goes back on its proxy, no other one is touched on this Resolve version until a person says so. Editing goes on, and renders from proxies are told |
| Bin locked by someone else | Try again later | The file is published anyway |
| Importing the rushes | `GetFileList` and `AddItemListToMediaPool` on the folders of the card, so that spanned clips come as Resolve reads them, and `ImportMedia` with a pattern for image sequences, which it lists one image at a time | What Resolve does not take is listed, the person tries again or imports it |
| Proxy generation | The API renders timelines, not clips: one temporary timeline, named `Banc proxy ...`, and one job per clip, DNxHR LB in `.mov`, format set in the project template. Only this job is started, by its identifier. | List the clips that failed; accept proxies made with any other tool, or by hand in Deliver, in `Proxy/`: the same button checks and links them |
| Following a render that hides the library | The project known before the render, by its identifier. Reading only, and `StopRendering` for a render proven to be Banc's | Only "Resolve renders" is known: the uploads wait, the rest follows the end |
| Render settings of the person | There is no `GetRenderSettings`. A job that is never started and a temporary preset hold them; they are loaded again before our render starts, and compared by adding a second job | No other proxy on this version of Resolve until a person says so |
| Following renders | Percentage, error field and a file that no longer changes, never the translated status. A queue that does not answer proves nothing | The user drops the file in `05_EXPORTS/` |
| Comments of an export in the timeline | `AddMarker` with custom data; a still placed by `AppendToTimeline` on a track made by `AddTrack`, read back; `SetTrackEnable` off in the renders of Banc | Markers only, with the address of the drawing. Without a way to turn the track off, the pictures are taken out of the temporary project |
| Starting Resolve for a render | Normal start in an open user session, no `-nogui` | The job returns to the queue |
| Rendering a version | Imported under a name that nobody else has, rendered, deleted. Found again by its name and identifier | A project that is not surely ours stays in the library, and the render fails |
| Closing Resolve after a render | `Quit`, only with no project open and nobody there | Resolve stays open |
| Modified file held open on Windows | Replace it when the project closes | "New version pending" stays shown |
| Reloading a modified clip | `ReplaceClip` with the same path | Ask to reopen the project |
| Shared library | `SetCurrentDatabase` when the library is already declared | Guided mode: four values to paste, once |
| Finding a project of Resolve | By its identifier (`GetUniqueId`), compared after opening by name, then by trying the others of the library | The person opens it by hand, Banc recognizes it |
| Creating a project | Provisional name with Banc's identifier, one workstation at a time by the server, final name once set up | The first one recorded wins, the other stays in the library and is reported |
| Project settings | `SetSetting`, each one read back; resolution, frame rate and color only in an empty project | Listed in the window, the project opens anyway |
| Cache and stills folders in a shared project | One path per OS, the same on every machine, set at each opening if it differs. The stills folder of another system is never replaced, its cache folder only when nobody else has the project open | The setting is listed as refused, the project opens anyway |
| Files of the current timeline | Paths of the clips, nested timelines followed through `GetMediaPoolItem` | Compound and multicam clips that cannot be opened are named; all the rushes of the project can still be fetched |
| Exporting a version | `ExportProject` by name once the project is closed, if the name is there once; compared with the newest version by what the `.drp` holds | Exported at the next opening; at most one automatic version per quarter of an hour, the last state never lost |
| Restoring a version | `ImportProject` under a new name, read back in the list of projects | Nothing is replaced: the window says that it was not imported |
| Bringing in a project begun without Banc | `ImportProject` of the `.drp` under a provisional name, then the rules of a new project | Nothing is linked: the window says that Resolve did not take the file |
| Version of a `.drp` | `DbAppVer` in its `project.xml` | Resolve refuses the file itself |
| Recognizing a missing file, or a proxy | Resolve reads the file in a bin of its own, and its length, frame rate, start and size of image are compared | A doubt: a person picks the file, or the proxy is left out |
| Replacing hundreds of clips | One comparison of every timeline for a group of clips, the first one alone | The whole group goes back, and replacing stops |
| Reaching a colleague's Resolve | At the address that PostgreSQL sees and the port that Resolve took, kept within four ports that Banc knows ahead | The port is read once the project is open. If it is another one, the window says so and what to do. That a Resolve learns the port of the others was seen from a PC to a Mac |
| Two versions of Resolve in one project | The project opens on both, but they refuse to talk to each other: seen with 21.0.4 and 21.1 | The window, `banc who` and the web admin name the older one. Nothing is refused, and a different third number says nothing |
| A colleague who is gone | Its address answers, then cuts the connection at once | Not measured: Resolve may close the project ([what to try](ROADMAP.md#session-3-resolve-and-the-shared-library-half-a-day)) |
| Collaboration mode | No documented function: one instruction in the window, when the project is created or when Resolve refuses it | The person turns it on in Resolve |
| Latency of collaboration | Warning above 40 ms | Work on a copy of the timeline; if it stays too slow, move the VPS closer |
| Upgrading the shared library | The first updated workstation opens it, alone, with a person there. Upgraded when the bridge sees the library open in the new version | The admin confirms it. Going back restores the dump made just before |
| Silent installation of a plugin | Signed arguments in the manifest, tried on one machine first | `manual` package with instructions |

`banc-session bridge-check` tries these behaviors in a temporary project on a real Resolve. Results are recorded in `docs/resolve-behavior.md`, per system and Resolve version. A result that contradicts this table corrects it.

Dropped with the prototypes: one project on another disk, and Dropbox-style placeholders (`docs/on-demand-files.md`).

## 13. Phases

Each phase groups features and their acceptance criteria. The order of work follows the lots of [`ROADMAP.md`](ROADMAP.md), which can run in parallel across phases.

### Phase 0. Skeleton

- Cargo workspace, `xtask`.
- All the continuous integration of section 15: workflows, protection of `main`, commit message check, `cargo xtask check`.
- Logs with rotation, TOML server configuration.

Acceptance:
- The three binaries build for every target.
- A PR with a formatting error, a clippy warning, a broken test or a badly named commit is refused by CI.
- Pushing directly to `main` is impossible.

### Phase 1. Enrollment, inventory, admin key

- Server: enrollment, invitations, machines, iroh endpoint and relay, minimal web admin.
- Agent: machine key, connection, heartbeat, system service, session helper, `banc://` link, inventory, Resolve version detection.
- Admin key: generation in the application, recovery code, fingerprint in the invitation.
- `cargo xtask idle-bench`: the command has existed since phase 0 for the agent on Linux. Extend it to the session helper, macOS and Windows.

Acceptance:
- One machine of each OS enrolls with a link, without a terminal.
- The admin sees the machines and their Resolve version.
- Resource targets at rest are met.

### Phase 2. Signed manifest, installation, Resolve version

- Package store, manifest editor, signature on publication.
- Agent: signature verification, comparison of local state against the manifest, installation (`copy`, `pkg`, `msi`, `exe`, `deb`, `rpm`, `run`, `font`, `manual`).
- Nothing is installed while Resolve is open. Banc only uninstalls what it installed.
- Opening projects is blocked if the Resolve version does not match.
- Machines-by-packages grid in the admin.

Acceptance:
- An `.ofx.bundle` plugin, a font, a LUT and a preset install by themselves on all three OSes.
- A manifest modified directly in the server database is refused by the workstations.
- A package whose hash does not match is refused.

### Phase 3. Volume, files, depot, cache

- Creation of the Banc volume on all three OSes, writing of the Mapped Mount.
- `banc-blobs`: store, hashes, verified transfer, resume, source selection.
- Depot role and Docker image. VPS cache.
- File classes, automatic and on-demand distribution, revisions, corruption detection, two-copy rule, deletions, freeing space.

Acceptance:
- A workstation publishes 50 GB then shuts down. Another one, on another network with no open port, fetches them.
- Two workstations on the same LAN exchange files without going out to the Internet.
- Between two remote workstations on a direct connection, 50 GB transferred do not move the VPS outbound counter.
- A downloading workstation takes its files from two other workstations at once.
- A modified `media` file reaches the others as a new revision. Two concurrent modifications give two files and two notifications.
- "Free up space" is refused for an original that has only one copy elsewhere.
- The cache never deletes a file missing from the depot.

### Phase 4. Projects in Resolve

- Python scripts for the Resolve bridge.
- Project creation with template and enforced settings.
- Ingest: verified copy, sending to the depot, proxies, import into bins.
- Automatic consolidation.
- Open, and export numbered versions.
- "Fetch the originals for this timeline".

Acceptance:
- A project created and filled on a Mac opens on Windows and Linux with its proxies linked.
- Music dragged from Downloads into the timeline ends up in `02_AUDIO/`, published, with no change in the timeline.
- A project of the local database never appears in Banc.

### Phase 5. Collaboration

- PostgreSQL and backups on the VPS, copy to the depot.
- `banc-tunnel`, `127.0.0.2` alias, library declaration using the option chosen.
- Simultaneous editing, automatic direct distribution between open workstations.
- Resolve version change procedure.

Acceptance:
- Two workstations behind two different home routers work in the same project, without a VPN or an open port.
- Music added by one is online for the other in less than a minute.
- PostgreSQL cannot be reached from the Internet on any port.
- A backup is present on the NAS and can be restored from Resolve.

### Phase 6. Rendering

- Intercepted local render and publication in `05_EXPORTS/`.
- Deferred render.
- Render delegated to a volunteer workstation or a dedicated machine.
- Notifications.

Acceptance:
- A render started by hand in Resolve appears in `05_EXPORTS/` for its author and in the project list for the others.
- A deferred render starts at the scheduled time.
- A machine missing a required plugin does not receive the render.

### Phase 7. Distribution and updates

- Signed automatic update, rollback if the new version does not start. Done.
- Installers: signed and notarized `.pkg`, signed `.msi`; `.deb` and `.rpm`: done, `packaging/linux/`. No AppImage: it cannot install a service.
- Depot as a Docker image for Synology and QNAP: done, `packaging/depot/`. (The server's Docker Compose setup: `packaging/server/`.)
- Nightly SQLite backup to the depot.

Acceptance:
- A new version reaches every workstation within the hour.
- A fresh install on a Mac shows no Gatekeeper warning.

### Phase 8. Finishing touches

- Project archiving: everything gathered on the depot, final `.drp`, cache and workstations freed.
- Admin dashboard: copies per project, workstation space, transfers, cache, renders.
- One-click diagnostics.
- One-page user documentation, admin documentation.
- Links to watch an export in a browser, comment on it and draw on the picture. Then the comments and drawings in the timeline.
- Invitation page: the right installer, the steps of each system, then the window installs the service and joins with one button, and says what is left to do.

## 14. Working with AI sessions

The lots, their dependencies, the rules for parallel work and the starting prompt are in [`ROADMAP.md`](ROADMAP.md).

## 15. Continuous integration and commits

To be set up in phase 0, before any product code.

### Repository rules

- `main` is protected: no direct push, no force push, everything goes through a PR.
- A PR can only be merged if all required checks are green and the branch is up to date with `main`.
- "Squash" merge. The PR title becomes the commit message on `main`, so it follows the same convention as commits.
- One branch per task, named `type/short-topic` (`feat/ingest-verified-copy`, `fix/tunnel-reconnect`).

### `ci.yml` workflow, on every PR and every push to `main`

Fast checks, on Linux, to get an answer within a few minutes:

- `cargo fmt --all --check`
- `cargo clippy --workspace --all-targets --locked -- -D warnings`
- `cargo nextest run --workspace --locked` and the doc tests
- SQL migrations applied to an empty database, then schema check
- Frontend: `pnpm lint`, `svelte-check`, `vitest`, `pnpm build`
- Python scripts for the Resolve bridge: `ruff check`, `ruff format --check`, compilation of each script
- `cargo deny check`: known vulnerabilities, allowed licenses, duplicate or banned dependencies
- Secret scanning of the diff (`gitleaks`)
- Commit message check (see below)

### `pr.yml` workflow, on every PR and every PR update

An answer within minutes: all of `ci.yml`, including clippy for macOS and Windows run from Linux, plus:

- **Tests on Windows**.
- **The window and the server image**, when their files change.
- **PR title** checked against the same convention as commits.
- Automatic cancellation of running executions when a new commit arrives on the same PR.

### `full.yml` workflow, after a merge and before a version is published

What costs more. Nothing is published if it fails. It is only for releases: the `full-ci` label can run it on a PR, when a person asks for it.

- **Three-OS matrix**: clippy and tests on macOS and Windows. The `banc-platform` code differs per OS; a check on Linux alone does not cover it.
- **Build of every target**: Linux amd64 and arm64, macOS arm64 and amd64, Windows amd64.
- **End-to-end integration tests**, on Linux, without Resolve (using the `banc-resolve` fake): a server, a depot and two agents started in containers. Scenarios: enrollment, signed manifest accepted and forged manifest refused, publishing and fetching a file, revision of a `media` file, refusal of a package with a modified hash, TCP tunnel to a test PostgreSQL.
- **Idle measurement**: `cargo xtask idle-bench` on the Linux agent. It fails if idle memory or CPU exceeds the targets of section 10.

### `nightly.yml` workflow, every night on `main`

- Full matrix of the three OSes and every target.
- `cargo deny check advisories` with the day's advisory database, to be warned about a vulnerability published in a dependency already in use.
- Long integration tests (large files, network cut simulated during a transfer, resume).
- An issue opened automatically on failure.

### `release.yml` workflow, on every push to `main`

- Build of every target, installers, signing and notarization.
- Binaries signed with the release key, kept in the CI secrets.
- Once the version is published, the page of the invitations, with its installers, on GitHub Pages. It cannot stop a release.
- Changelog generated from the commits.

### Other settings

- Build cache (`Swatinem/rust-cache`) to keep runs short.
- `Cargo.lock` committed and `--locked` everywhere.
- Dependency updates proposed every week by Renovate or Dependabot, as grouped PRs.
- GitHub Actions minutes on a private repository cost more on macOS and Windows than on Linux. That is why PRs mostly run on Linux and the three-OS matrix waits for the merge. Check current pricing when starting.

### `cargo xtask check`

A local command that runs the same checks as `ci.yml`. The PR runs all of them on GitHub. Before a commit, the quick steps and the tests of the crates that changed are enough: several lots at once on one machine made the full run take more than twenty minutes. Nothing is merged before every check is green on GitHub.

### Commit naming

Conventional Commits convention, checked by CI on every commit of a PR and on its title.

```
type(scope): description

Optional body: why this change, not how.

Refs: phase 3
```

- **Types**: `feat`, `fix`, `refactor`, `perf`, `test`, `docs`, `build`, `ci`, `chore`.
- **Scopes**, one per commit, among: `server`, `agent`, `session`, `blobs`, `tunnel`, `resolve`, `platform`, `proto`, `ui`, `scripts`, `packaging`, `ci`, `docs`.
- The scope is required for `feat`, `fix`, `refactor`, `perf` and `test`. It is optional for `docs`, `build`, `ci` and `chore`, which often touch the whole repository.
- **Description** in English, starting with a verb in the imperative mood (`add`, not `added` or `adds`), no capital letter and no final period, 72 characters at most for the first line.
- A breaking change carries a `!` after the scope and a `BREAKING CHANGE:` line in the body.
- A commit does one thing. A refactor and a feature go in two commits.
- The footer cites the plan phase. The `Refs:` line is required.
- Dependabot commits keep their own format and are not checked.

Examples:

```
feat(blobs): prefer direct sources over the cache
fix(tunnel): reopen the stream after a relay outage
test(agent): cover the rejection of a badly signed manifest
ci: add the idle measurement to PRs
refactor(platform)!: group Resolve paths by OS
```

Refused messages: `update`, `wip`, `fix bug`, `corrections`, `feat(agent): added the heartbeat`, or any message without a type.
