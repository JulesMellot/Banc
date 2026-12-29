# Banc roadmap

What was built and what is left, cut into lots that can each be given to one AI session. 7.2 is left; the rest is now in the hands of a person, with the tests of [section 7](#7-what-only-a-person-can-do). Last updated on 2026-12-26, with lots 8.7 to 8.22 and the new icon.

- [`PLAN.md`](PLAN.md) says what Banc must do. It wins on product behavior.
- This file says what was built, in what order, what is left, and which tests to do by hand.
- There are no prototypes any more. Where Resolve's behavior is not confirmed, the choice and its fallback are in section 12 of the plan.

## 1. Where the code stands

| Area | On `main` | Missing |
|---|---|---|
| Joining a team, inventory, admin key | Done, with a link that helps to install Banc and one button that does the rest (8.9), a command that resets a forgotten admin password (#40), optional two-step sign-in and delays after failures (7.4) | Hand test on the three systems |
| Signed manifest, package installation | Done, with rules that recognize what was installed without Banc (2.1), and the installer of Resolve, downloaded in advance and run on a click (2.2) | Hand test; the silent installation of Resolve never run on a real machine |
| File transfer | Verified transfer, resume, depot replication, a depot image for a NAS (3.8); several sources at once, nearest first, uploads held to half of the line outside the local network (3.5), and paused during a render (6.1); an optional cache on the VPS until the depot has a file, and **Publier et éteindre** (3.9) | Admin setting for the limit |
| Shared projects | Folders, classes, revisions, conflicts, synchronization by hand and automatic (#54), also on a notice while Resolve is closed, one choice per workstation of what it keeps (8.21), one copy of each file (#47), numbered versions on the server (#45), templates and the link with Resolve's project (#58), versions made when a project closes and restored from the window (4.5), originals of the current timeline fetched on request (4.7), history of the files, restoring and retired files (3.7), freeing space once the other copies are proven (3.6), files imported from elsewhere copied, published and replaced in Resolve (4.6) | Freeing and consolidation never run on a real Mac or PC |
| Adding rushes | Verified copy of a card, and the message that allows formatting it once the depot proved that it holds every file (#57); import into bins by day, camera and card, by itself and once for the whole team (8.18), and proxies rendered by Resolve, checked and linked (4.8); anything dropped on a project sorted, copied and imported (8.7) | Never run with a real card, nor on a Mac or a PC |
| Banc volume | Coded for the three systems, on a disk chosen once in the window; an unplugged disk is missing, never empty (3.4) | Never run on a real Mac or PC; moving it to another disk |
| Updates | Signed, with rollback; announced, then installed when a person agrees (#39); a `.deb` and an `.rpm` with the service, the window, the links and the tray icon, tried in containers on five systems (7.3) | Signed installers; Linux packages never run with Resolve nor on a real desktop |
| Backups | The server's database, identity and shared library, encrypted for the admin key and kept by the depot every night, with an alert after 48 hours; a restore procedure run in containers; monthly check of the depot's files (7.1) | Never tried on a real NAS nor on Coolify or Dokploy |
| Dashboard | The first page of the web admin says whether something can be lost today, why, and which files are in one place only; copies per project, space of the disks, transfers per month (8.1); what the NAS holds, folder by folder (8.15) | Never seen with the files of a real team |
| Archiving | A finished project put away once the depot has everything, freed on each workstation on a click, or by itself once the admin key allowed it, reopened complete, from its last version if Resolve lost it; its content deleted for good by an order signed with the admin key (8.2) | Never run on a real Resolve nor a real NAS |
| Terminal | The command `banc` on every machine, brought by the installation and by the update: status, doctor, projects, cards, logs, and a report to send for help (8.5) | Tried for real on Linux only; the update to it on macOS and Windows runs in the full CI |
| Window | Redesigned, like the web admin (8.4): one project at a time, its media as the tracks of a timeline, one plain answer per camera card, and everything about the computer in one place ([its design](../ui/DESIGN.md)) | Never used by a real editor |
| Diagnostics | Team journal and JSON export | |
| Guides | One page for [editors](guides/monteur.md), one for [camera assistants](guides/assistant-camera.md) and one for the [admin](guides/administrateur.md), in French, with their button names checked against the interface (8.3) | Never followed by a real editor |
| Resolve bridge | Reads the library, project, clips and timeline of the shared database, self-test (#44); creates, opens and sets up projects from the window (#58); exports and imports versions (4.5); lists the files of the current timeline (4.7); replaces the file of a clip, compares every timeline and goes back on a difference (4.6); imports rushes, renders and links proxies without touching the person's queue and settings (4.8) | Only the self-test has run on a real Resolve (8.10, 8.11). A save of Resolve that fails on a Mac far from its library is not explained |
| Resolve's preferences | Banc volume with its Mapped Mount, and local scripting, set with Resolve closed (#51) | Read on a real Mac and PC (8.12), not written there yet; guided by hand on Linux |
| Collaboration | PostgreSQL with hourly backups, off by default (#46); tunnel from the workstation (#48); joining the library from the window (#56); who has a project open, slow or cut link, folders of a Mac and a PC (5.4); change of the version of Resolve at a signed date, after a backup confirmed by the depot (5.5); the Resolves of a project connected to each other (8.13) | Never run on a real Resolve, nor a real upgrade of the library; collaboration mode is turned on by hand |
| Rendering | Renders made in Resolve copied to `Exports/`, published with their timeline and listed (6.1); renders asked from the window, for later or for another machine, with the permission of each machine (6.2), done on a workstation that nobody uses and published in `Exports/` (6.3); notifications of the system for a render, a conflict and a safe card, and an optional webhook for Discord, Slack and ntfy (6.4) | Never run on a real Resolve; renders in several files are only listed; a plugin outside the manifest is not noticed; no notification seen on a real desktop, nor a message sent to a real service |

**Released.** 0.18.0 (2026-12-24), with installers for macOS and Windows and packages for Linux, has everything in the table above, the `banc` command (8.5) included. Changing the admin password (8.6) came after it, in the server image. 0.17.0 was the first one with the Linux packages (7.3) and the new design of the window and of the web admin (#93, #94).

**52 lots of 53 are done.** 7.2 (signed installers) is on hold until the product works on real machines (decision B). Until then, macOS and Windows warn at the first installation. Only the self-test has run on a real Resolve, on a Mac and on a PC ([results](resolve-behavior.md)): the tests of [section 7](#7-what-only-a-person-can-do) come before any new work.

## 2. Order

A lot can start when everything in its "Needs" column is merged. Lots of the same wave can run in parallel.

| Lot | Title | Needs | Size | Main area |
|---|---|---|---|---|
| **Wave 0: clear the way** | | | | |
| 0.1 | Merge the two branches in progress, publish a release | | S | release |
| 0.2 | Unreliable Windows test, dependency updates | | S | tests, `Cargo.lock` |
| **Wave 1: independent foundations** | | | | |
| 3.1 | One copy of each file instead of two | 0.1 | L | agent files |
| 3.2 | Automatic synchronization while Resolve is open | 0.1 | M | control channel, session |
| 3.3 | Mapped Mount and scripting preference | 0.1 | M | `banc-resolve`, session |
| 4.1 | Resolve bridge | | L | `banc-resolve`, scripts |
| 4.2 | Project versions, server side | 0.1 | M | server |
| 4.3 | Ingest: verified copy of a card | 0.1 | M | agent CLI, window |
| 5.1 | PostgreSQL and its backups | 0.1 | M | packaging |
| 5.2 | PostgreSQL tunnel | 0.1 | M | `banc-tunnel` |
| 2.1 | Package detection rules | | M | manifest, agent |
| **Wave 2: usable day to day** | | | | |
| 3.4 | Choice of the disk | 3.1 | S | platform, window |
| 3.5 | Several sources, upload limits | 3.1 | M | agent files |
| 3.6 | Free up space, two-copy rule | 3.1 | M | agent, server, window |
| 3.7 | History, restore, retired files | 4.2 | M | server, window |
| 3.8 | Depot image for a NAS | 0.1 | S | packaging |
| 4.4 | Create and open a project in Resolve | 5.3 | M | bridge, window |
| 4.5 | Project versions on the workstation | 4.2, 4.4 | S | session, bridge, window |
| 4.6 | Consolidation | 3.2, 4.4 | L | session, bridge |
| 4.7 | Originals of the current timeline | 4.4 | S | bridge, agent |
| 4.8 | Proxies and import into bins | 4.3, 4.4 | L | bridge, session |
| 2.2 | Resolve installer | 2.1 | M | manifest, agent |
| **Wave 3: collaboration and rendering** | | | | |
| 5.3 | Joining the shared library | 3.3, 4.1, 5.1, 5.2 | M | bridge, window |
| 5.4 | Several people in one project | 4.4, 5.3 | M | bridge, server, window |
| 6.1 | Renders made in Resolve | 3.2, 4.4 | M | session, bridge |
| 6.2 | Render queue, server side | 4.2 | M | server |
| 6.3 | Deferred and delegated renders | 4.5, 4.7, 6.1, 6.2 | L | session, bridge |
| 3.9 | VPS cache | 3.5 | L | server, agent files |
| **Wave 4: finish** | | | | |
| 5.5 | Changing the Resolve version | 2.2, 5.4, 7.1 | M | manifest, server |
| 6.4 | Notifications | 6.1, 6.2 | S | server, session |
| 7.1 | Backups on the depot, monthly check | 3.1, 3.8, 5.1 | M | server, depot |
| 7.2 | Signed installers for macOS and Windows | certificates | M | packaging, CI |
| 7.3 | Linux packages and tray icon | 0.1 | M | packaging, platform |
| 7.4 | Admin sign-in: TOTP, rate limit | 0.1 | S | server, web admin |
| 8.1 | Dashboard: copies, space, transfers | 3.6, 3.9 | M | web admin |
| 8.2 | Archiving a project | 3.6, 3.7, 4.5 | M | server, agent |
| 8.3 | User and admin guides | 5.4 | S | docs |
| 8.4 | Redesign of the window and of the web admin | 8.1 | L | `ui` |
| 8.5 | The `banc` command in a terminal | 7.3 | M | agent, platform, packaging |
| 8.7 | Dropping rushes and assets | 4.8, 8.4 | L | agent, resolve, session, `ui` |
| 8.8 | Bringing in a project begun without Banc | 4.3, 4.5, 4.6 | L | bridge, agent, session, `ui` |
| 8.9 | An invitation that helps to install everything | 7.3, 8.4 | L | `ui`, server, platform, CI |
| 8.10 | What the bridge does while Resolve renders | 4.8, 6.1, 6.3 | M | bridge, scripts, session |
| 8.11 | Dialogs, sequences and slow jobs of a real Resolve | 8.10 | M | bridge, scripts, session |
| 8.12 | What the first real workstations showed | 3.3, 4.5, 8.10 | M | resolve, platform, agent, session |
| 8.13 | The Resolves of a project reach each other | 5.2, 5.4 | L | tunnel, agent, server, packaging |
| 8.14 | A home page in French and English | 8.9 | M | `ui` |
| 8.15 | What the NAS holds, folder by folder | 8.1 | M | server, `ui` |
| 8.16 | Links to watch an export and comment on it | 3.8, 6.1, 8.4 | L | server, blobs, `ui` |
| 8.17 | Comments and drawings in the timeline | 8.16, 4.6, 6.3 | L | bridge, scripts, session, `ui` |
| 8.18 | The files of a project already in Resolve | 4.8, 8.7 | L | server, agent, session, `banc-resolve`, `ui` |
| 8.19 | Direct links, with no open port | 3.3, 5.2, 8.13 | L | link, agent, server, `ui`, packaging |
| 8.20 | The video of a link straight from the NAS | 8.13, 8.19 | L | agent (depot), server, `ui`, packaging |
| 8.21 | Offload a project, files that come by themselves | 3.2, 3.6, 8.2 | L | agent, session, `banc-proto`, `ui` |
| 8.22 | Numbered folders | 8.7, 8.18 | M | proto, server, agent, session, scripts, `ui` |
| 8.23 | Rushes left to the NAS on purpose | 8.1, 8.15, 8.21 | S | server, `ui` |
| 8.24 | Cards copied on a shoot | 8.7, 8.18, 8.21 | L | agent, `banc-blobs`, `banc-proto`, `ui`, docs |
| 8.25 | Edit on camera proxies | 8.7, 8.18, 8.21 | L | proto, server, agent, session, `banc-resolve`, scripts, `ui` |
| 8.26 | A staged first launch | - | M | `ui` |
| 8.27 | Several languages | - | L | `ui`, session helper, server |
| 8.28 | What the camera wrote in its clips | 8.24 | L | proto, agent, server, session, scripts, `ui` |
| 8.29 | A window for the camera assistant | 8.24, 8.28 for its last part | L | proto, server, agent, `ui`, docs |
| 8.30 | See the first launch again | 8.26 | S | `ui` |

Every lot is merged except 7.2, which waits for the certificates.

## 3. Rules for parallel work

One lot = one branch = one worktree = one PR.

These files are touched by many lots:

| File | Rule |
|---|---|
| `migrations/NNNN_*.sql` | Numbers must follow each other without a gap. Take the next free number at the last rebase before merging. Never renumber or edit a merged migration. Then run `cargo xtask schema`. |
| `banc-proto/src/{local,services,control,project}.rs` | Add variants, never change or reorder existing ones. An older peer must refuse a new request cleanly, and new fields carry `#[serde(default)]`. |
| `banc-proto/src/diagnostics.rs` | Every new event name goes in the allowlist and gets its French label. |
| `ui/src/lib/i18n/fr.json` | Add keys grouped under the prefix of the lot (`ingest.*`, `version.*`). |
| `Cargo.lock` | On conflict, take `main`'s version and let Cargo complete it. |
| `CLAUDE.md` | One or two lines per lot, only for a decision that binds later lots. The rest goes in the page of `docs/` for that area. |
| This file | Each PR ticks its own lot in section 6, nothing else. |

- **Everything merged is published.** A `feat` or `fix` merge makes a release. A lot that is only half of a feature must not show anything in the interface.
- **The full CI is only for releases.** A lot is ready when the fast checks of its PR are green. Do not add the `full-ci` label or start `full.yml`. If the release then fails, fixing it comes before any new lot.
- **Do not widen a lot.** Something missing or wrong elsewhere goes in the PR description.
- **Unconfirmed Resolve behavior** follows section 12 of the plan: check the result, have a fallback, add a check to the bridge self-test (lot 4.1).

## 4. Prompt to start a lot

```
Read CLAUDE.md, then docs/ROADMAP.md (sections 3 and 5, lot <N>), then the
sections of docs/PLAN.md that the lot cites.
Do lot <N> only, in a new worktree and a branch `type/short-topic` from an
up-to-date origin/main. Check first that every lot it needs is merged.
Before coding, list the files you will change and any point where the code
contradicts the lot.
Finish with the checks before a commit (CLAUDE.md, "Commits and CI"), the
docs of the area, the lot ticked in section 6, and a PR. In its description:
what is tested, what is not, and the steps to try by hand. The footer is `Refs: phase <first digit of N>`.
```

For lots 0.x, the footer is `Refs: phase 7`.

## 5. The lots

### 0.1 Merge the two branches in progress, publish a release

- Finish, check and merge `feat/announced-updates`, then `feat/admin-password-reset`.
- If the macOS jobs of the release fail with "not acquired by Runner", run them again: it is GitHub's capacity.
- **Done when** a version after 0.7.2 is in the releases, with its macOS and Windows installers and a signed `update.json`.

### 0.2 Unreliable Windows test, dependency updates

- `a_machine_revoked_before_a_restart_can_still_join_again` failed on Windows in PR #37, whose changes are outside its workspace. The panic is in `Agent::ask`, `banc-agent/tests/agent.rs:199`, when the test helper reads the answer: probably the named pipe closing during a restart. Find the cause. If the agent drops a request while stopping, fix the agent, not the test.
- Then the Dependabot PRs #33, #36 and #37: fix what is red in the "Format, conventions, scripts, dependencies, secrets" job.
- **Done when** the test passes 50 times in a row on Windows in CI and the three PRs are merged or closed with a reason.

### 2.1 Package detection rules

Plan: section 3. Today Banc knows a package only if it installed it, or if a person confirmed it.

- **Build**: an optional `detect` list per package build in the manifest: `file_exists`, `bundle_version`, `registry`, `ofx_bundle`, `font`. Leave `command` out: nothing needs it yet. Reading goes in `banc-platform`, the decision stays pure in `banc_agent::packages`. A detected package at the right version counts as present, and Banc still never removes it.
- **Watch**: an agent that does not know `detect` must keep working with a new manifest. Check that signature verification covers the exact bytes, whatever fields are known.
- **Done when** a plugin installed by hand before Banc shows as present instead of as a conflict, with tests for each rule on each system.

### 2.2 Resolve installer

Plan: section 8.

- **Build**: a Resolve build per system in the manifest, using the existing `pkg`, `exe` and `run` kinds and their signed arguments. The agent downloads it in advance and installs it with Resolve closed. If the silent installation fails, the window offers to open the verified installer by hand.
- **Watch**: installers weigh several GB. Check the upload limit of the web admin and the disk space of the VPS.
- **Done when** a workstation with the wrong version shows why it is blocked and reaches the right version from the window. Automatic switchover is lot 5.5.

### 3.1 One copy of each file instead of two

Plan: section 5. Today the agent keeps a private copy of every file, so a project takes twice its size. With rushes, this blocks real use.

- **Build**: files of the Banc volume are registered in place. The user process names a project and a relative path; the service opens the file itself under the fixed volume, hashes it and serves it from there. `Store::import` already keeps only an outboard and a record. For a received file, the private copy is dropped once the file is in place and verified.
- **Security**: the service runs as root and local users write to the volume. Accept only `valid_path`, open each folder without following links, refuse symbolic links, junctions, hard links (link count above 1) and anything that is not a regular file. Never accept an absolute path. Write the tests of these refusals first.
- **Keep**: the depot stores by hash as today, and `banc-agent publish` keeps working for files outside the volume.
- **Migration**: private copies already present are dropped when the project file is verified, never before.
- **Done when** a synchronized project takes its own size plus less than 1%, a file changed on disk is reported and not served, and the two-workstation and depot tests still pass.

### 3.2 Automatic synchronization while Resolve is open

Plan: sections 5 and 10.

- **Build**: the server sends "project N changed" on the control channel to connected agents. The local endpoint gets a request that waits for the next change, so the session helper does not poll. While Resolve is open, the helper starts `banc-agent project sync` (as the user) for each project already on this workstation: when Resolve opens, on a notice, every 5 minutes, and when Resolve closes. Two changes within a few seconds make one run.
- **Watch**: the helper detects Resolve cheaply, stays under 10 MB, and does nothing while Resolve is closed. A file still being written must not be published: wait until its size and date are stable.
- **Interface**: the window shows the last synchronization and what is waiting. Conflicts give a notification through the tray icon.
- **Done when** two agents and a server in a test exchange a file without a command, and `idle-bench` still passes. Until 4.4, "open on a Banc project" simply means "Resolve is open".

### 3.3 Mapped Mount and scripting preference

Plan: sections 4 and 11. Formats: [`prototypes/p1/preferences.md`](prototypes/p1/preferences.md).

- **Build**: `banc_resolve::preferences`, a parser and writer for `config.dat` and `.config.data` that keeps every other line as it is. It adds or repairs the Banc entry, its counts, and `System.Scripting.Mode = 1`. The session helper runs it with Resolve closed.
- **Rules**: backup first, write to a temporary file then rename, compare before writing, change nothing when it is already right. An unexpected format means no write, and the window shows the setting to make by hand.
- **Linux**: the folder is not confirmed. Do not write there; show the guided mode.
- **Done when** tests cover the macOS and Windows excerpts, a different number of entries, an entry already present, a wrong entry, and an unknown format. By hand: a clip imported on the Mac is online on the PC without touching the preferences.

### 3.4 Choice of the disk

Plan: section 5. Idea: [`on-demand-files.md`](on-demand-files.md), first part.

- **Build**: the agent lists the usable disks with their free space, and `PrepareVolume` takes one of the identifiers it listed, never a path. Default: the internal disk with the most free space. The window asks at the first synchronization only, with the default selected.
- **Not here**: moving an existing volume, one project on another disk.
- **Done when** the volume is created on the chosen disk on the three systems, and an unplugged disk shows as missing and never as an empty project.

### 3.5 Several sources, upload limits

Plan: section 5, "Fetching".

- **Build**: split a large file into ranges and ask several direct sources at once; the protocol already carries ranges. A slow or failed source gives its ranges back. Same LAN first, then direct, then relay. Upload capped at half the measured outbound rate, no cap on the LAN, paused during a render.
- **Watch**: memory during a transfer, and the depot on a small NAS processor.
- **Done when** a test downloads one file from two sources, loses one midway and finishes. Record the throughput and memory in `measurements.md`.

### 3.6 Free up space, two-copy rule

Plan: section 5, "Copies and safety of originals" and "Workstation disk space".

- **Build**: per project and class, the space used here against the total. "Libérer de l'espace" removes local files the depot holds. A published location is not enough: ask the depot to confirm the hash at that moment. An original also needs a copy on a machine other than the depot and this one.
- **Then**: the synchronization must treat a freed file as absent on purpose, neither deleted nor to be fetched again. Alert below 10% free space. Offer projects not opened for 30 days.
- **Tests first**: this lot deletes local files. Cover the depot offline, a stale location, a file changed since its publication, a file open in Resolve, and two workstations freeing the same original at the same time.
- **Done when** freeing is refused in each of those cases.

### 3.7 History, restore, retired files

Plan: section 5, "Modified files" and "Deletions".

- **Build**: list the revisions of a file with author and date, and restore one as a new revision. Mark a file `retired`: no longer distributed, still in the depot. Rename a project. The web admin and the window show the history.
- **Watch**: a retired file still on a workstation must not come back as new at its next synchronization.
- **Not here**: deleting content. That is lot 8.2.
- **Done when** a replaced logo can be restored from the window and reaches the other workstation.

### 3.8 Depot image for a NAS

Plan: section 13, phase 7.

- **Build**: a Docker image of the agent for amd64 and arm64, joined through an environment variable or `docker exec`, with one volume for state and files. Same workflow as the server image. Guide for Synology and QNAP. The container has no update of its own: the guide says how to update the image.
- **Watch**: the machine key must survive a new container. Run as a normal user if the agent allows it.
- **Done when** a test in CI starts the server and the depot in containers, publishes a file and finds it in the depot.

### 3.9 VPS cache

Plan: section 5, "VPS cache".

- **Build**: a quota in the server configuration, off by default. The server accepts a proxy or media file only when the depot cannot be reached directly, or for "Publier et éteindre". It serves the file like any source. Least requested files leave first, and never before the depot has confirmed them. Originals never go there. Count the bytes sent directly, through the relay and from the cache, per project and per month.
- **Security**: agents must check content from the cache like any other.
- **Done when** workstation A publishes and shuts down, B fetches with the depot offline, the depot catches up later, and only then can the cache let the file go.

### 4.1 Resolve bridge

Plan: sections 2, 6 and 12. Every Resolve lot depends on this one: keep it small and settle its interface first.

- **Build**: a `Bridge` trait in `banc-resolve`, with two implementations: the real one, which runs an embedded Python script and reads one JSON object, and a fake that keeps projects, bins, clips and timelines in memory. First commands: state of Resolve, current project, clips added since the last call (identifier and path), items of the current timeline.
- **Python**: find a usable interpreter on each system. If there is none, a clear state, "Python missing", which the admin solves with a Python package in the manifest. No step for the editor.
- **Errors**: separate "Resolve closed", "scripting disabled", "Python missing", "refused by Resolve" and "timed out". Every call has a time limit. Never compare a text that Resolve translates.
- **Self-test**: `banc-session bridge-check` creates a temporary project in the open Resolve, tries each behavior of section 12 of the plan, deletes what it created, and prints JSON. Each later lot adds its checks. A person runs it once per system and per Resolve version, and the result goes in `docs/resolve-behavior.md`.
- **Watch**: calls run only in the user session, one at a time, never from the service. At most one process a minute while Resolve is open.
- **Done when** the fake and the real script pass the same contract tests, the script side running against a simulated `DaVinciResolveScript` module.

### 4.2 Project versions, server side

Plan: section 7.

- **Build**: numbered `.drp` versions (hash, number, author, date, comment). Requests: publish a version, list versions.
- **Rule**: no lock. The server gives the number, records the version it started from, and never overwrites one.
- **Not here**: Resolve, and any window screen.
- **Done when** tests cover two simultaneous publications, a repeated request, and a server restart.

### 4.3 Ingest: verified copy of a card

Plan: section 6, "Adding rushes".

- **Build**: `banc-agent ingest` as the user: source, shoot day, camera. Copies to `Rushes/D03/CamA/Carte01/`, one folder per card, keeping the card's structure, hashes while reading, reads the copy back to verify it, resumes after an interruption, and writes a report in `.banc/`. The window has the "Ajouter des rushes" screen with progress. Then the normal synchronization publishes.
- **Rules**: never write to the card. Names that do not exist on the three systems are reported before copying. A file already present with the same content is skipped; with another content, it stops with an error.
- **"Two verified copies"** appears only when the depot has confirmed every file. This message makes someone format a card: test it first, including with a depot that goes offline midway.
- **Not here**: proxies and import into Resolve (lot 4.8).

### 4.4 Create and open a project in Resolve

Plan: sections 4 and 6.

- **Build**: project templates in the web admin (resolution, frame rate, color management, proxy format). "Ouvrir dans Resolve" synchronizes, starts Resolve if needed, then creates or loads the project in the shared library and applies the enforced settings of section 4. `can_open_projects` decides whether opening is allowed.
- **Identity**: keep Resolve's own project identifier in `.banc/`, not only its name. A different project with the same name is renamed, never overwritten.
- **Settings**: read each one back after writing it. One that Resolve refuses is listed in the window and does not block opening.
- **Done when** the whole path works on the fake, and by hand on a Mac and a PC.

### 4.5 Project versions on the workstation

Plan: section 7.

- **Build**: when a project closes, and on request in the window, export a `.drp` and publish it as a version. Skip it when nothing changed. The window lists the versions and restores one as a new project in the shared library, never over the current one.
- **Done when** a version published on a Mac is restored on a PC with its timeline and linked proxies, and cutting the network during a publication loses nothing.

### 4.6 Consolidation

Plan: section 6, "Automatic consolidation", and section 12.

- **Build**: while Resolve is open on a Banc project, take the new clips from the bridge. A clip outside the volume is copied into `Audio/`, `Graphics/` or `Media/`, verified, published, then replaced in the project. Above 5 GB, ask first. Same name and other content: rename the second.
- **Replacement**: before and after `ReplaceClip`, compare the number of timeline items and the start, end and source range of those using the clip. On a difference, point the clip back at its original path, stop replacing on this Resolve version, and report it. The copy stays published either way.
- **Watch**: image sequences, camera folders of several files, generators and compound clips have no simple path. Skip what is not a plain file, and list it.
- **Done when** a music file dragged from Downloads is in `Audio/`, published, with the timeline unchanged; and a failed replacement is retried later without a second copy.

### 4.7 Originals of the current timeline

Plan: section 5.

- **Build**: the bridge gives the paths used by the current timeline, compound clips included when the API allows it. The synchronization accepts a list of paths to fetch. The button "Récupérer les originaux de cette timeline" shows the size first, then the progress.
- **Done when** only those originals are fetched, and a missing one is named.

### 4.8 Proxies and import into bins

Plan: section 6, "Proxies", and section 12.

- **Build**: after an ingest, import the clips into bins by day, camera and card, then generate the proxies with Resolve's render queue in individual clips, into `Proxy/` next to each original. The queue already present is saved and put back. The same mechanism handles proxies dropped there by any other tool, which the synchronization already publishes.
- **Choice for the user**: Resolve cannot be used while it renders. Offer "maintenant" or "à la fermeture du projet".
- **Checks**: name, duration and start timecode equal to the original's. Then check the link, and call `LinkProxyMedia` if it is missing. A clip that fails is listed and does not stop the others.
- **Done when** a card added on one workstation is editable from its proxies on another.

### 5.1 PostgreSQL and its backups

Plan: section 7, "On the VPS".

- **Build**: PostgreSQL 18 in both Compose setups, on an internal network with no published port, with its password generated at the first start. Hourly backup in a format Resolve can restore, with a retention limit. A script to restore one. Off unless enabled, so existing servers do not change.
- **Watch**: together with the server, it must fit in 2 GB. Measure it. The upgrade of an installed server must need nothing by hand on Coolify or Dokploy.
- **Done when** `smoke-test.sh` checks that the database is unreachable from outside, and restores a backup into an empty database.

### 5.2 PostgreSQL tunnel

Plan: section 7, "The tunnel".

- **Build**: in `banc-tunnel`, one iroh stream per TCP connection, with its own ALPN. The agent listens on `127.0.0.2:5432` only while Resolve is running. The server connects it to one fixed address from its configuration: the agent never chooses the destination. On macOS the service adds the `lo0` alias.
- **Watch**: a revoked machine loses its tunnels at once. A port already taken is reported. The relay must be enough when no direct connection exists.
- **Done when** a test sends traffic through two agents to a test PostgreSQL, cuts the connection, reconnects, and revokes one agent. Measure the added latency.

### 5.3 Joining the shared library

Plan: section 7, "Declaring the library in Resolve", and section 12.

- **Build**: the bridge looks for the library with `GetDatabaseList` and selects it with `SetCurrentDatabase`. If it is not declared, the window shows the four values with a copy button each and detects by itself that it is done. The password travels over the authenticated control channel and never enters logs or diagnostics.
- **Manual step**: one paste per workstation, once (decision A, section 7).
- **Not here**: writing Resolve's list of libraries, or generating a `.resolvedbkey`.
- **Done when** a workstation joins once and never sees the screen again, even after a Resolve restart.

### 5.4 Several people in one project

Plan: section 7.

- **Build**: turn Resolve's collaboration on where the API allows it, otherwise with one instruction. Before opening, check that automatic files are present. Show who has the project open. Warn above 40 ms of latency, and when the tunnel drops.
- **Consolidation**: a bin locked by someone else means trying again later. The workstation that imported the clip does the replacement.
- **To settle**: the cache and stills folders of a project open on a Mac and a PC. Resolve keeps one path for both, and each opening replaces the other's ([projects](projects.md#settings)).
- **Done when** two workstations behind two home routers edit the same project, and music added by one is online for the other in under a minute.

### 5.5 Changing the Resolve version

Plan: section 8.

- **Build**: a new version and switchover date in the signed manifest, installers downloaded in advance, projects closed, no connection left to the database, a backup confirmed by the depot, then installation. A workstation not updated stays blocked. After the change, the preferences format is checked again (3.3) and the admin is asked to run `bridge-check`.
- **Rule**: without a confirmed backup, the switchover does not start.
- **From lot 2.2**: the installer is already downloaded in advance and the installation starts with a click (`Shared::install_resolve`). The date needs its own field in the manifest, beside `resolve`: `resolve` is the version required now, and older agents read it that way.
- **Done when** the whole sequence passes in a test with fake installers, including a workstation that was off during the switchover.

### 6.1 Renders made in Resolve

Plan: section 9, "Intercepted local render".

- **Build**: follow the render queue while Resolve is open. A finished render outside `Exports/` is copied there. It is published with its timeline, author and date, and appears in the window.
- **Uploads**: pause them during a render, left out of lot 3.5. Refuse the requests of the other machines in `Files::serve_file` rather than hold them, so that they turn to another source (see `banc_agent::files::uplink`).
- **Rule**: "finished" means 100%, no error, and a file whose size no longer changes. The status text is translated and must not be used.
- **Done when** a render started by hand on a French Resolve appears for the others, and a cancelled one does not.

### 6.2 Render queue, server side

Plan: section 9.

- **Build**: jobs with project version, timeline, preset, time, machine and state. Order of choice: free dedicated machine, idle volunteer, own workstation. A machine is eligible only with the right Resolve version and every required package. A job whose machine disappears returns to the queue, once.
- **Principle**: a job is data. The machine accepts it only if its owner has allowed renders for others in the window. The server cannot turn that on.
- **Done when** the choice of machine is a pure tested function, and two machines cannot take the same job.

### 6.3 Deferred and delegated renders

Plan: section 9.

- **Build**: the session helper takes a job, fetches the exact project version and the originals of its timeline, starts Resolve, renders, publishes in `Exports/`, then closes what it opened. Never while someone is using Resolve on that machine.
- **Limits to state in the interface**: a user session must be open on the machine, and the machine must be awake. Do not use `-nogui`.
- **Done when** a render asked on a laptop runs on another machine and comes back, and a missing plugin or original is reported before starting.

### 6.4 Notifications

- **Build**: system notifications for a finished render, a conflict and a safe card. An optional webhook on the server for Discord, Slack and ntfy, set in the web admin, https only.
- **Watch**: project and file names leave the server through the webhook. Say so next to the setting.
- **Done when** each event notifies once, and an unreachable webhook delays nothing.

### 7.1 Backups on the depot, monthly check

Plan: section 5, "NAS depot".

- **Build**: a consistent nightly copy of SQLite and the latest PostgreSQL backup, sent to the depot, encrypted for the admin key since the depot should not read them. Retention on the depot. A monthly low-priority check of every stored file; a damaged one is withdrawn and fetched again from another machine. The admin sees the date of the last good backup, with an alert after 48 hours.
- **Done when** a server is rebuilt from a depot backup alone, following a written procedure that has been run once.

### 7.2 Signed installers for macOS and Windows

- **Blocked** until the certificates exist (decision B, section 7).
- **Build**: signed and notarized application on macOS, signed installer on Windows, in the `Bundles` workflow, secrets in CI only. Every program inside is signed too, since updates replace them one by one.
- **Watch**: the first signed version must install over an ad-hoc one through the automatic update, without losing the machine key.
- **Done when** a fresh Mac and a fresh PC show no warning, and `update-e2e` passes from the last unsigned version.

### 7.3 Linux packages and tray icon

- **Build**: `.deb` and `.rpm` with the service, the window and the `banc://` link, attached to each release. Tray icon through StatusNotifierItem over D-Bus, without GTK in the session helper.
- **Watch**: package manager and automatic update must not fight over the same files. Choose one and write it down.
- **Done when** both packages install in a container test, and the helper stays under 10 MB with its icon.

### 7.4 Admin sign-in: TOTP, rate limit

- **Build**: optional TOTP with recovery codes, and slower sign-in after failures, per account and per address. Take the address from the proxy only if the configuration trusts it. The password reset command also resets TOTP.
- **Done when** tests cover a replayed code, clock drift, and the fact that failures cannot lock the only admin out for good.

### 8.1 Dashboard: copies, space, transfers

- **Build**: per project, the number of verified copies and the originals with only one; per workstation, free space; per month, the share of direct, relay and cache traffic; the date of the last backup.
- **Done when** the first page answers "can I lose something today?" without a click.

### 8.2 Archiving a project

- **Build**: check that the depot holds everything, store a final `.drp`, set the project to `archived`, then offer each workstation to free it. It can be reopened. Deleting an archived project's content is a separate admin action that requires typing its name.
- **Watch**: content shared with another project must stay.
- **Done when** an archived project is reopened complete on a workstation that never had it.

### 8.3 User and admin guides

- One page for editors, in French: join, open, add rushes, publish, what the messages mean. One page for the admin: server, depot, packages, backups, what to do when a machine is lost. With real screenshots.

### 8.4 Redesign of the window and of the web admin

- **Built** in #93 and #94, on [one design](../ui/DESIGN.md): one main action per screen, short texts, one plain answer per camera card.

### 8.5 The `banc` command in a terminal

- **Built**: [`banc`](workstation.md#the-banc-command), a front to `banc-agent` and `banc-session`, put in the `PATH` by the service at its start. Readable by a person, `--json` for a script, fixed exit codes.
- **Left out**: the list of the machines of the team and how this one reaches them. The agent does not know it, and the window does not show it to an editor: it would take a new request to the server. `banc who` says who has a project open.

### 8.6 Changing the admin password

- **Built**: a chosen password, [in the web admin](server.md#changing-the-password) with the current one, or in the container with `banc-reset-password --choose` once it is forgotten.

### 8.7 Dropping rushes and assets

- **Built**: [drop anything on a project](ingest.md#dropping-anything), in the window or with `banc add`. Banc sorts it, shows the plan, copies and checks once agreed, then imports it into the bins of Resolve in the same click.
- **By hand**: on a real Mac and a real PC, drop a disk with two cards, a folder of sounds and one of images, with the project open in Resolve. The bins must follow the folders, and a second drop must add nothing.

### 8.8 Bringing in a project begun without Banc

- **Built**: "Ajouter un projet existant" in the window and `banc import` in a terminal, [from an exported `.drp`](projects.md#a-project-begun-without-banc). The whole Media Pool is listed and shown before anything is copied, missing files are looked for in a folder, whole cards go to the rushes, and the clips point at the copies in groups.
- **Left out**: picking a project already in the shared library. Resolve only tells the identifier of the project it has open, so the list could offer one that Banc already has. Exporting it to a `.drp` does the same.

### 8.9 An invitation that helps to install everything

- **Built**: the link of an invitation opens [a page](server.md#the-page-of-an-invitation) that gives the right installer and copies the invitation. In the window, [one button](workstation.md#joining-a-team) installs the service and joins, and "Il reste à faire" says what is left. `banc://` links still work.
- **Removed on the way**: a workstation with a single disk gets its volume right after joining, so nobody has to open a project before setting up Resolve.
- **By hand**: the page in the browsers of the team, the copied invitation on a Mac that asks before a paste, and the end of the Windows installer. In session 1.

### 8.10 What the bridge does while Resolve renders

- **Built**: what the first runs on a real Resolve showed. [During a render](resolve-bridge.md#while-resolve-renders) it hides its library and refuses every change, so the observation of the minute failed until the end, and Banc could neither follow nor stop its own renders. The project known before the render is now followed, the uploads wait for any render, and what changes something waits for the end. A job that Resolve refuses once is asked for again.
- The simulated Resolve and the fake behave as [measured](resolve-behavior.md#during-a-render): a call that changes something during a render fails the tests.
- **Left out**: image sequences that Resolve lists one image at a time on Windows, and versions of an unchanged project, which the next self-test tells more about.
- **By hand**: steps 1 of session 3, 3 of session 4, and 1 to 4 of session 5, on the Mac and on the PC.

### 8.11 Dialogs, sequences and slow jobs of a real Resolve

- **Built**: what the first complete self-tests showed, with Banc 0.20.1. A [dialog that waits](resolve-bridge.md#while-a-dialog-waits) is told from a Resolve that is busy, and is no failure of what Banc was doing. The dialogs that can be foreseen are avoided. A job is asked for during 10 seconds. An [image sequence](ingest.md#image-sequences) comes in as one clip. The self-test says after which call Resolve stops answering.
- **Not solved**: [a save that fails](resolve-behavior.md#a-save-that-fails) on the Mac, as a render starts. Banc now saves before each of its renders, on a guess.
- **By hand**: the self-test again on both machines, then steps 3 and 5 of session 3, and 1 and 3 of session 4, with a folder of numbered images. Open on one machine a project that the other has open without collaboration: the window names who has it.

### 8.12 What the first real workstations showed

Four faults found with 0.20.1 on a Mac and a PC.

- **Preferences of Resolve**: both files end with a path that has no key, and Banc refused them. [Such lines](resolve-preferences.md#what-is-written) now stay as they are, and Banc is as strict as before on what it changes.
- **Speed of a Mac**: launchd kept the slow type of the service until the Mac restarted. The service now [loads itself again](workstation.md#a-list-that-launchd-keeps), once, at a quiet moment.
- **Versions of an unchanged project**: Resolve never writes the same `.drp` twice, so every closing made a version. Banc now compares [the saved state](projects.md#nothing-changed), and only for a closed project.
- **Memory of the session helper**: [which figure counts](measurements.md), per system. The helper no longer keeps the texts that it never shows.
- **Not solved**: the helper takes 14.8 MB on a Mac, above its target of 10 MB. A bare icon in the menu bar already takes 10.
- **By hand**: write the preferences on both machines and open Resolve; update a Mac from 0.20.0 or older, wait 10 minutes without restarting it, and look at `launchctl print system/com.banc.agent | grep "spawn type"`; open and close a project without a change, then with one, and look at its versions; read the footprint of the helper on the Mac.

### 8.13 The Resolves of a project reach each other

- **Built**: what the first project opened on two machines showed. Each Resolve [connects to the others](resolve-behavior.md#several-people-in-one-project) and closes the project if it cannot. Each workstation now has [its own address](server.md#an-address-per-workstation) in PostgreSQL, and the agents [carry the connections](workstation.md#between-the-resolves-of-a-project), directly or through the relay. The window names the machine to update when two people cannot be in a project together.
- **Seen on a Mac and a PC** (0.21.0, one network): the project stays open on both, and Resolve learns the port of its colleague. With 21.0.4 and 21.1, [the two refuse to talk to each other](resolve-behavior.md#several-people-in-one-project), so changes come late and the chat goes one way. Banc now names the older version, and connects from the address of the colleague.
- **Not solved**: how Resolve takes a colleague who left without closing. Whether the rest works with the same version on both.
- **By hand**: steps 6 to 9 of session 3, after a redeployment of the server and an update of Banc on both machines.

### 8.14 A home page in French and English

- **Built**: the address of the invitations, opened without one, shows [a home page](server.md#the-home-page) that presents Banc: one day of an invented team as a timeline that can be played, when a card can be wiped, the same tools everywhere, and whose machines these are. French or English, like the browser or as chosen.
- **Left out**: a field to paste an invitation, the installers and the list of what was tested, removed after a first look. One line at the bottom says that Banc is still being tested: change `site.foot.state` in both languages when it no longer is.
- **By hand**: the page on a real phone, and in Safari and Firefox. The preview of a link in a chat.

### 8.15 What the NAS holds, folder by folder

- **Built**: a page of the web admin for [the depot](server.md#what-a-depot-holds): its disk, what takes the space, what it should have and has not, and a browser of its folders with search, sorting and the details of a file. It only reads what the server already knew: no new message, no migration, and it works with an older depot.
- **Left out**: watching an export, which is lot 8.16. One line for a whole image sequence. Retired files in the folders: they count in the space, and are in the history of the project.
- **By hand**: the page with a real NAS, online then off, and on a real phone.

### 8.16 Links to watch an export and comment on it

- **Built**: from the web admin, a [link](server.md#links-to-watch-an-export) that plays an export in a browser, with or without a password, for a number of days, cut at once. An export is shared from its project, or from its page of the NAS. The page has a player by frames and time codes, keys, and says in words what it cannot play. The video goes from the depot to the browser by verified parts, and nothing of it stays on the server.
- **Comments** tied to a frame, with marks on the bar, answers, "done" for the team, and drawings on the picture (freehand, arrow, rectangle), [kept as strokes](server.md#links-to-watch-an-export). What is new shows in the list of the links.
- **Left out**: a count of what the links sent, an English page, and removing an ended link from the list.
- **By hand**: drawing with a finger and with a pen; the page on a real iPhone and a real Android phone, in Safari and Firefox, with an export of Resolve in H.264 and one in HEVC. A real NAS at home, with its real line.

### 8.17 Comments and drawings in the timeline

- **Built**: the comments of a link [come into the open timeline](projects.md#comments-of-an-export-in-the-timeline) on a click, from the window or with `banc review`. A marker for each comment, with its answers. A transparent PNG for each drawing, on a track of its own. It shows first what it will add, adds nothing twice, and takes away what it added and nothing else. The renders of Banc hide the drawings, and a person who renders by hand is warned. A [notification](notifications.md) tells when comments arrive, one for all that a person writes in a row.
- **Decided**: red to do, green done. Two seconds per drawing. The pictures are files of the project, in `Graphics/Banc review`, so that every workstation and the final version have them. A marker that a person changed is theirs. Banc refuses another frame rate, asks when the start is not known, and warns when the timeline may have changed.
- **Left out**: following the shots that moved since the export, since only the name of the timeline is known. Sending a change of a marker back to the page. Taking away the marker of one comment that was removed on the page.
- **By hand**: session 5, steps 7 to 12, and the check `review` of the self-test.

### 8.18 The files of a project already in Resolve

- **Asked by the user** after the first test with two machines: why are the rushes not there once a project is open?
- **Built**: while a project is open in Resolve, its files [come into bins by themselves](ingest.md#the-import), whoever added them, at the opening and when others arrive. The server remembers which files had a clip, so that one deleted, moved or renamed stays so for the whole team, and lets one machine at a time import. Calls of about 10 seconds, a progress and a stop in the window. The import button is gone, except to go on after a stop or a refusal.
- **Left out**: clips made from a proxy whose original is elsewhere. Making a longer clip of a sequence that grew. A switch in the web admin: nothing showed a need for one.
- **By hand**: session 4, steps 9 to 12, and the check `import_beside` of the self-test.

### 8.19 Direct links, with no open port

- **Built**: a workstation and the server, and two workstations or a depot in different homes, talk [directly](server.md#direct-links-with-no-open-port) once their routers allow it, with nothing to open or to set. The relay of the server takes over when a path fails, and the link [comes back to direct](workstation.md#direct-or-relayed) by itself in a few seconds. `banc status`, `banc doctor`, the window and the web admin say whether each link is direct, since when, why not, and its latency. `banc-check-udp` tries it from the server.
- **Corrected** after the first real try (0.22.0, 2026-12-26): two workstations stayed relayed after an update of the server, until the next one. The server never used the part that keeps its address for itself, and so [spoiled their way in](server.md#direct-links-with-no-open-port); the simulation did use it, and saw nothing. Machines that arrive together also spoiled each other's. They now all call first, in every order of start, and the tries never stop.
- **Decided**: the public address comes from two services of the authors of iroh, which see an address and nothing else. `BANC_ADDRESS_DISCOVERY` changes them or turns them off for the whole team.
- **Left out**: asking the router for a port (UPnP, NAT-PMP), which would leave one open for incoming calls in each home. The page of a review in a browser, which cannot use these links: it would need WebRTC, in a lot of its own.
- **By hand**: session 7, from step 3.

### 8.20 The video of a link straight from the NAS

- **Built**: the video of a link goes [from the depot to the browser](server.md#the-video-straight-from-the-nas) with WebRTC, with no open port, and comes back to the server when that fails, both without a cut. The page checks each part against the hash. The list of links says which way was used, and an admin can turn the direct way off.
- **Decided**: a service worker that answers the ranges of the `<video>` element, rather than Media Source, which would need to read the files in the page. Two outside services tell a browser its address, `BANC_REVIEW_DISCOVERY` changes them or turns them off. No TURN server: without a direct path, the VPS.
- **Seen**: Chromium, Firefox and the WebKit of Playwright between simulated routers, with the [figures](measurements.md#lot-820-the-video-of-a-link-straight-from-the-nas-2026-12-26). Never a real NAS, a real router nor an iPhone.
- **Left out**: IPv6, and a depot reached through TCP. The setting is for all the links, not for each.
- **By hand**: session 7, from step 6. An iPhone above all: no simulated browser stands for it.

### 8.21 Offload a project, files that come by themselves

- **Asked by the user** after the first weeks with two workstations: remove a project from a computer in two seconds and come back later, keep the proxies only, offload everywhere when a project is archived, and stop clicking in Banc to be up to date.
- **Decided** (2026-12-26): one choice per project and per workstation, [**Tout**, **Proxys seulement** or **Rien**](projects.md#what-a-workstation-keeps). The live proof of a depot is enough to free a file, also a rush. The rule to format a card does not change. An archive frees the workstations by itself only with a permission signed by the admin key.
- **First part, built**: the choice in the window and in `banc keep`, followed by each synchronization, cut or not. What the depot does not prove stays and is named. The disk is never filled. **Ouvrir dans Resolve** offers to come back.
- **Second part, built**: [an archive](projects.md#freeing-the-workstations) empties every workstation once the admin signed it, and the web admin says which will happen. A notice of the server is enough to synchronize [with Resolve closed](projects.md#without-anyone-asking), with no polling.
- **Watch**: the files of a card that was never told "safe" stay on the workstation.
- **By hand**: session 4, steps 7, 13 and 14, and session 6, step 2.

### 8.22 Numbered folders

- **Built**: a new project has [numbered folders](projects.md#the-folders-of-a-project), `01_RUSHES/D01/CAM_A/CARD_01` to `05_EXPORTS`, and the same bins in Resolve. Dropped sounds go to `MUSIC`, `VOICE` or `SFX` when the name of a folder says so. Exports that went to `Export/` in an older project are pointed out, and moved on a click.
- **Decided** (2026-12-26): English names only. New projects only: the folders of an existing one never change. [An older Banc never sees such a project](projects.md#a-banc-that-does-not-know-the-numbered-folders): the server holds it back, and the others are told which workstation to update.
- **Left out**: moving a project from one layout to the other. The paths that Resolve keeps would all break.
- **By hand**: sessions 1 and 3: the folders of a new project, and the order of the bins in Resolve.

### 8.23 Rushes left to the NAS on purpose

- **Asked by the user** (2026-12-26): since lot 8.21 a rush is often on the NAS alone, and the first page was always red. A calm line for the rushes taken off the workstations on purpose, and the alert unchanged for all the others.
- **Built**: the server [remembers the release](server.md#can-something-be-lost-today) that left a content to the depots alone, and forgets it when a workstation has the content again. The first page, the list of files, the projects and the pages of the NAS say the same thing. A silent or damaged depot brings the alert back.
- **Watch**: rushes freed before this version stay an alert, since nobody wrote down why. Fetching them on a workstation and freeing them again settles it.

### 8.24 Cards copied on a shoot

- **Asked by the user** (2026-12-29): the camera assistant plugs a card in, clicks once and chooses it, and the editor receives everything live. The naming of the cameras is something that can be added to. The NAS matters most, since the rushes can go to the other computers from there.
- **Built**: [one click](ingest.md#one-click), with a question only for what cannot be known; [the cameras as data](cameras.md), with a command that prints the list of a card; the proxies of a camera put where Resolve looks for them; each clip sent once verified, [proxies first and the depot first](peer-files.md#who-goes-first); [the rushes later](ingest.md#the-rushes-later) on a poor connection. No Resolve needed.
- **Decided**: "Vous pouvez la formater" still needs the live proof of the depot, and this is no setting.
- **Left out**: a second disk written during the copy; noticing by itself that a card is plugged in; linking the proxies and the clips of two cards of one camera; making a proxy from an `.LRV` or an `.LRF`.
- **By hand**: session 9.

### 8.25 Edit on camera proxies

- **Asked by the user** (2026-12-29): on a shoot, the proxies made by the camera reach the editor long before the originals. Edit on them at once, then get the originals under the same clips.
- **Built**: [clips made from the proxies](ingest.md#clips-on-their-proxies), by themselves and once for the team; the originals linked as soon as a workstation with the project open has them, proven before and after; the count in the window and in `banc proxies`; renders, the queue and the archive that say it.
- **Decided**: an original of another shape or with other sounds waits for a person as soon as a timeline uses its clip. A render of the queue from proxies is refused, not marked.
- **Watch**: the effect of `LinkFullResolutionMedia` is documented nowhere. The check `link_originals` of the self-test tells it, and until then the fallback is what protects.
- **By hand**: `banc-session bridge-check`, check `link_originals`, on each system, then a card of a camera that films open gate with its own proxies.

### 8.26 A staged first launch

- **Asked by the user** (2026-12-29): an onboarding for new people, with a beautiful animation, like Arc or Dia.
- **Built**: [the first launch](workstation.md#joining-a-team), one drawing that never cuts: clips fill a timeline, fold into the B, become the timeline of the team, a card to try with, then the lines of the real window. Nothing more is needed to join than before.
- **Left out**: the invented project of the mock-up. The last scene opens on the real "Ce poste", with what is left to do.
- **Seen**: Chromium and the WebKit of Playwright, with a simulated agent. Never WebView2, nor a real Mac.
- **By hand**: session 1, on each system: is the opening smooth?

### 8.27 Several languages

Banc follows the system or browser in French and English. The [workstation](workstation.md#language) and [web admin](server.md#language) remember personal choices locally. The team chooses a separate language for webhook messages.

The invitation and export pages ship only their own texts. The guides stay in French. Check the tray and notifications on each system with a real user session.

### 8.28 What the camera wrote in its clips

- **Asked by the user** (2026-12-29): take as much information from the camera as possible, and find a rush quickly to look at it.
- **Built**
  - [Readers](cameras.md#what-the-camera-wrote-in-its-clips) in pure Rust for each family of cameras: bounded, tried with damaged files, with what each one gives and what nobody has seen. `banc read-clip` prints what a clip says.
  - [The same facts for the whole team](cameras.md#for-the-whole-team), by the content of the clip, on the server and in its backup. The rushes copied before get theirs at the end of a synchronization, a few seconds at a time.
  - [**Retrouver un rush**](projects.md#finding-a-clip) in **Médias**, and `banc find`: the clip plays in the window from its proxy, or from itself when the web view reads it.
  - [In Resolve](cameras.md#in-resolve): a clip that the import makes gets what Resolve did not read by itself, in its empty fields only.
- **Rules**: a missing value is not shown, never guessed. The position of the shoot (GPS) and the serial numbers are not kept. A file made to break the reader costs its facts, and never the copy: "Vous pouvez la formater" depends on none of this.
- **Left out**: the reel, the timecode, the date and the good take are not written in Resolve, nor anything in a clip made from a proxy.
- **Watch**: no real clip was read, and the names of the metadata come from public scripts. On Linux, the web view may refuse to play a clip.
- **By hand**: session 9, steps 7 to 10, and the check `clip_metadata` of the self-test.

### 8.29 A window for the camera assistant

- **Asked by the user** (2026-12-29): a role of its own for the camera assistants who bring the rushes, and a window really made to help them.
- **To build**
  - A role of a person, chosen in the invitation and changed later by the admin. A server or an agent of an earlier version must not break on it.
  - With this role the window opens on the shoot of the day: the cards, which ones may be formatted, what is still leaving and at what speed, and one main action, **Copier une carte**. Nothing about Resolve is asked, installed or reported as missing.
  - Find a clip and look at it (8.28), mark it as good and write a note that the editor gets with the clip in Resolve.
  - The report of the day: cards, clips, lengths, sizes, copies, notes. To print or to send as a file.
  - Free the space of a card once the NAS has proved it, with the rule of [freeing space](projects.md#freeing-space).
- **Built**: [the role](server.md#the-role-of-a-person), and [the page of the day](ingest.md#on-the-workstation-of-a-camera-assistant), with the button that finds the cards by itself, the speed and the time left, the room counted in cards, the sound and the theme for full sun. [Good takes and notes](ingest.md#good-takes-and-notes) reach the team and the clip in Resolve. [The report of the day](ingest.md#on-the-workstation-of-a-camera-assistant) is printed or saved as a table. [The clips of the shoot](ingest.md#on-the-workstation-of-a-camera-assistant) are shown by day.
- **Rules**: "Vous pouvez la formater" keeps its rule. The role limits what is shown and what the server accepts from this person: it archives, erases, retires and signs nothing.
- **By hand**: session 9, by someone who has never seen Banc.

### 8.30 See the first launch again

- **Asked by the user** (2026-12-29): the admin can play the opening again in the window.
- **Built**: [a line in **Ce poste**](workstation.md#joining-a-team) for the role of admin. It plays the whole first launch with invented answers, says that it is a demonstration, and can be left at any moment. It changes nothing on the workstation and asks nothing to the server.
- **Seen**: Chromium, with a simulated agent.

## 6. Progress

Tick a lot in the PR that finishes it. One lot per line, so that parallel PRs do not conflict.

- [x] 0.1 Merge the two branches in progress, publish a release
- [x] 0.2 Unreliable Windows test, dependency updates
- [x] 2.1 Package detection rules
- [x] 2.2 Resolve installer
- [x] 3.1 One copy of each file instead of two
- [x] 3.2 Automatic synchronization while Resolve is open
- [x] 3.3 Mapped Mount and scripting preference
- [x] 3.4 Choice of the disk
- [x] 3.5 Several sources, upload limits
- [x] 3.6 Free up space, two-copy rule
- [x] 3.7 History, restore, retired files
- [x] 3.8 Depot image for a NAS
- [x] 3.9 VPS cache
- [x] 4.1 Resolve bridge
- [x] 4.2 Project versions, server side
- [x] 4.3 Ingest: verified copy of a card
- [x] 4.4 Create and open a project in Resolve
- [x] 4.5 Project versions on the workstation
- [x] 4.6 Consolidation
- [x] 4.7 Originals of the current timeline
- [x] 4.8 Proxies and import into bins
- [x] 5.1 PostgreSQL and its backups
- [x] 5.2 PostgreSQL tunnel
- [x] 5.3 Joining the shared library
- [x] 5.4 Several people in one project
- [x] 5.5 Changing the Resolve version
- [x] 6.1 Renders made in Resolve
- [x] 6.2 Render queue, server side
- [x] 6.3 Deferred and delegated renders
- [x] 6.4 Notifications
- [x] 7.1 Backups on the depot, monthly check
- [ ] 7.2 Signed installers for macOS and Windows
- [x] 7.3 Linux packages and tray icon
- [x] 7.4 Admin sign-in: TOTP, rate limit
- [x] 8.1 Dashboard: copies, space, transfers
- [x] 8.2 Archiving a project
- [x] 8.3 User and admin guides
- [x] 8.4 Redesign of the window and of the web admin
- [x] 8.5 The `banc` command in a terminal
- [x] 8.6 Changing the admin password
- [x] 8.7 Dropping rushes and assets
- [x] 8.8 Bringing in a project begun without Banc
- [x] 8.9 An invitation that helps to install everything
- [x] 8.10 What the bridge does while Resolve renders
- [x] 8.11 Dialogs, sequences and slow jobs of a real Resolve
- [x] 8.12 What the first real workstations showed
- [x] 8.13 The Resolves of a project reach each other
- [x] 8.14 A home page in French and English
- [x] 8.15 What the NAS holds, folder by folder
- [x] 8.16 Links to watch an export and comment on it
- [x] 8.17 Comments and drawings in the timeline
- [x] 8.18 The files of a project already in Resolve
- [x] 8.19 Direct links, with no open port
- [x] 8.20 The video of a link straight from the NAS
- [x] 8.21 Offload a project, files that come by themselves
- [x] 8.22 Numbered folders
- [x] 8.23 Rushes left to the NAS on purpose
- [x] 8.24 Cards copied on a shoot
- [x] 8.25 Edit on camera proxies
- [x] 8.26 A staged first launch
- [x] 8.27 Several languages
- [x] 8.28 What the camera wrote in its clips
- [x] 8.29 A window for the camera assistant
- [x] 8.30 See the first launch again

## 7. What only a person can do

### Tests on real machines

An AI session has no Resolve. One person can do almost all of this with a Mac, a PC and a NAS, in this order: each session needs the one before. The [admin's guide](guides/administrateur.md) and the [editors' guide](guides/monteur.md) give the clicks. If a guide is wrong or unclear, that is a result too.

Before you start:

- Use a server for tests, projects made for the test, and copies of files. Sessions 4, 5 and 6 delete files, change clips and use the render queue.
- Keep a terminal open on each machine, on the screen or [over SSH](workstation.md#several-machines-over-ssh), with [`banc`](workstation.md#the-banc-command). `banc doctor` before each session says what is wrong, `banc logs --follow` shows what happens, and `--json` suits an AI that drives the terminals. The steps that test the window or a message are to be done in the window.
- For each step, note the date, the systems, the versions of Banc and Resolve (`banc status`), and what you saw. When something fails, take a picture of the message, run `banc report` on each machine concerned, and use **Tout télécharger en JSON** in **Diagnostics**.
- Stop at a failure that loses a file or changes a timeline. Note the others and go on.

#### Session 1: install (half a day)

| | Do | Expected |
|---|---|---|
| 1 | Server, first admin and admin key: steps 1 and 2 of [`phase1-checklist.md`](phase1-checklist.md). Turn the shared library on. | The key has the same fingerprint in the window and in the web admin. |
| 2 | Install Banc on the Mac and on the PC as an editor would, from the link of an invitation: steps 3 to 7 of the same list. Once with a standard account on the Mac. Then type `banc doctor` in a new terminal of each. | No terminal is needed to install. `banc` is found, and the only problems are Resolve and the software still to install. Note the exact words of the warnings of macOS and Windows: the guide relies on them. |
| 3 | Install the depot with [its guide](../packaging/depot/README.md). Publish a file, then replace the container. `banc status` in the terminal of the container shows where it stands. | The web admin still shows one depot, online. |
| 4 | Create a project from the window and synchronize it on both machines. | The Banc volume appears, on the disk you chose. The folders are numbered, from `01_RUSHES` to `05_EXPORTS`. A file put in `02_AUDIO` on one arrives on the other, by itself with Resolve open, or with `banc sync <project>` on each. |
| 5 | On a Linux workstation, if you have one (Rocky with Resolve, or KDE or Ubuntu): install the package by a double click, open Banc from the menu, click an invitation link. Agree to an update with Resolve open, then close it. | After the next login the icon is there with its menu, on GNOME with the extension. The update waits for Resolve to close. |

#### Session 2: packages (one hour)

| | Do | Expected |
|---|---|---|
| 1 | [`phase2-checklist.md`](phase2-checklist.md), on both machines. | As written there. |

#### Session 3: Resolve and the shared library (half a day)

| | Do | Expected |
|---|---|---|
| 1 | On each machine, with a project open on a local library, run the [self-test](resolve-bridge.md#the-self-test): `banc bridge-check`. | A report `bridge-check.json`. Keep it: it goes to the next AI session. |
| 2 | Join the shared library from the window, on both machines. Run the self-test once more. | **Ce poste est relié à la bibliothèque de l'équipe.** The settings of Resolve you had are untouched. |
| 3 | Open a new project from the window on one machine, then on the other. Rename it in Resolve and open it again. Create another, and press the button on both machines at the same time. | One project in Resolve each time, never two. |
| 4 | Import a clip from the Banc volume on one machine, open the project on the other. | The clip is online on both. |
| 5 | Close a project in Resolve. Close it again unchanged. Restore the version on the other machine. `banc versions <project>` lists them. | A version within two minutes, then none. The restored project has its timeline, media and proxies; the current one is untouched. |
| 6 | Redeploy the server and update Banc on both machines. Open the same project in collaboration on both, on one network, then from two homes. Each one edits a bin and a timeline, and writes in the chat. Once with the same version of Resolve on both. | The project stays open on both, and each sees the changes and the messages of the other (seen with one version, on one network and with the Mac on a phone). A change of a timeline shows very fast once the link to the server is direct, and very late through the relay (seen, not measured). Left to see: the name of the other, and the seconds with a direct link and with a relayed one. With two versions, the window names the older one. |
| 7 | With the project open on both, note the port of Resolve: `lsof -nP -iTCP -sTCP:LISTEN` on the Mac, `netstat -ano` on the PC. | 50059 on the PC. On the Mac, the first of [its four ports](workstation.md#between-the-resolves-of-a-project): 50063, plus 4 for each Mac or Linux workstation enrolled before it, revoked ones included. Seen: 50067 for the second one. |
| 8 | Kill Resolve on one machine (not a normal exit), keep the project open on the other, then close it and open it again there. | Note whether Resolve keeps the project, says something, or closes it: this is not known. |
| 9 | Close Resolve on the Mac and wait ten seconds: `ifconfig lo0`. | No address in `127.77` is left. |

#### Session 4: rushes and files (one day)

| | Do | Expected |
|---|---|---|
| 1 | Copy a real card with the depot off, close the window, then turn the depot on. | **Ne formatez pas, le NAS n'a pas encore tout** first. Then one notification, and **Vous pouvez la formater**. `banc cards <project>` never says SAFE before. |
| 2 | Copy a second card of the same day and camera. Unplug it in the middle, plug it back, then press **Reprendre la copie**. Then add the first card again. | The window shows `CARD_02` before the copy, and it goes on there. The first card goes back to `CARD_01`, and no file is copied twice. |
| 3 | On a copy of a project with two jobs waiting in Deliver: import the card, make the proxies, stop in the middle, start again. Another time, quit Resolve during a render, then press **Retirer maintenant**. | The two jobs, the render settings and the target folder are as before. No `Banc proxy` is left. The other machine edits from the proxies. |
| 4 | On the PC, with only the proxies, open a timeline made on the Mac, with a nested timeline, a compound clip and an image sequence. Fetch its originals. Unplug the network in the middle, then press **Reprendre**. | The size matches, only these originals arrive, and the compound clip is named. |
| 5 | On a copy of a project, import files from Downloads and the Desktop, and edit with them. | The clips point to the copies in the project, and no timeline changed. |
| 6 | Change the same file on both machines while one is offline, then connect it. | Two files, and both people are told. |
| 7 | On files that do not matter: choose **Rien** for a project on one machine, close the window at once, and look again later. Press **Ouvrir dans Resolve**, then come back with **Proxys seulement**. Another time with the depot off, then on. | The folder only keeps `.banc`. Note how long it takes for how many GB. Nothing goes with the depot off, and the window names it. Everything comes back, and the project of Resolve is as before. |
| 8 | Unplug the disk of the volume, run `banc doctor`, then plug it back. | **Le volume Banc est introuvable…**, and nothing deleted or published. |
| 9 | With cards, sounds and images already in a project, open it from Banc on the Mac, then on the PC a minute later. | Everything is in its bins without a click, once. The PC adds nothing twice, and says who is adding files if it comes too early. Note whether Resolve asks about the frame rate at the first clip. |
| 10 | Delete a clip, move another, rename a third. Close and open the project on both machines. Then drop a sound on the project, on the machine where Resolve is not in front. | The three stay as you left them. The sound comes in a few minutes on both. |
| 11 | Play a timeline, then select a clip, then several, while files come in. Hold a bin on the other machine. | Your bin and your clip are still selected. With several clips selected, nothing moves. Note any stutter. The held bin is filled later. |
| 12 | Open a project with thousands of files and a few image sequences. Press **Arrêter**, quit Resolve, open it again, then press **Reprendre le rangement**. | Resolve freezes for some seconds at most: note how many, and the time per file. Nothing comes back before you press the button, and nothing is there twice. |
| 13 | Choose **Tout** on a machine whose disk is too small for the project. | The window says so before. Banc stops before the disk is full, says how many files wait, and the proxies are there. |
| 14 | Quit Resolve on both machines. Add a sound on one and press **Mettre à jour maintenant**. Look at the other a minute later, without opening anything. | The sound is there. Note the memory and the CPU of the session helper an hour later. |

#### Session 4b: a project begun without Banc (half a day)

On a copy of a real project, with its files on an external disk or a network share. Run the self-test before: `existing_media`, `drp_version` and `replace_command` matter here.

| | Do | Expected |
|---|---|---|
| 1 | Export the project from Resolve, with another project open. Press **Ajouter un projet existant**, give the `.drp` and a name. | Banc asks before it closes the open project. Then the plan, with every file of the project: compare its count with Resolve. Nothing is in the folder of the project yet. |
| 2 | Before the export, rename the folder of a few clips: a video, a sound, a still. Use **Chercher dans un dossier**. | The video is found. The sound and the still are a doubt, and wait for you. |
| 3 | Agree. Unplug the disk in the middle, plug it back, then press **Reprendre**. | The same card folder goes on, and no file is there twice. |
| 4 | At the end, compare each timeline with the first project: cuts, colors, markers, proxies, synchronized sound. Note how long the clips took. | The same. The clips to finish by hand are named. The first project and its files did not change. Banc adds no clip a second time by itself. |
| 5 | Open the project on the other machine. | Sounds, images and proxies are online. **Récupérer ceux de la timeline** brings its originals. |
| 6 | Give the same `.drp` and the same name on both machines at the same time. | One project in Banc. The second machine is told that the name is taken. |
| 7 | Export from a later version of Resolve, if you have one. Then give a `.drp` cut in half. | Both refused with a clear message, and no project created. |

#### Session 5: renders and notifications (half a day)

| | Do | Expected |
|---|---|---|
| 1 | Render a timeline to the Desktop, with Resolve in French. Then cancel one halfway. | The first is under **Exports** on the other machine within a few minutes, with its timeline. The second is not. |
| 2 | During a render of more than five minutes, fetch from the other machine a rush that only this one has. | The window says that it renders. The other machine still shows who has the project open, and the rush arrives after the end. |
| 3 | Allow the renders on the second machine, close Resolve there and leave it for 5 minutes. Ask for a render from the first. | It comes back in **Exports**. No `Banc render` project is left, and Resolve is closed. |
| 4 | Ask again: with a preset the second machine does not have; with its screen locked; moving the mouse before the start, then during it; opening a project during it; ending `banc-session` during it. | The missing preset is named. Your project stays open. |
| 5 | Name a timeline with an apostrophe and an emoji, and ask for its render from the other machine. | A notification on the first one. Note under which name macOS shows it, and whether it asks something. With the notifications of the system off, the text is on the tray icon. |
| 6 | Set Discord, Slack and ntfy in turn and press the test button. Name a timeline `@everyone`. | The messages arrive, and nobody is called. |
| 7 | On a copy of a project, share an H.264 export. From a phone, write three comments, two with a drawing, and answer one. | One notification a few minutes later, not three. |
| 8 | Open the timeline, then **Exports**, **Voir ce qu'il y a à ajouter** and **Ajouter à la timeline**. | The markers are on the pictures that were commented on. The drawings look like those of the page, at the same place and size, for two seconds. No clip nor other track moved. |
| 9 | Add again. Then answer on the page, mark one as done, change the text of another marker by hand, and add again. | Nothing twice. The answer is in the note, the done one is green, and the marker you changed is as you left it. |
| 10 | Ask Banc for a render of this timeline. Then render it by hand. | No drawing in the first one. A warning for the second. |
| 11 | Put a clip of yours on the track, then press **Retirer ce que Banc a ajouté**. | Your clip and its track stay. Everything else of Banc is gone. |
| 12 | Hold the timeline open on the other machine, in collaboration, and add from this one. Then look at the drawings from the other machine after a few minutes. | Banc says that the timeline is held, or adds. Note which. The drawings are online on both. |

#### Session 6: the admin (one day, on the server for tests)

| | Do | Expected |
|---|---|---|
| 1 | Archive a project closed in Resolve, and free it on both machines. Delete it in Resolve, press **Supprimé dans Resolve ?**, reopen it, and open it on the machine that never had it. | Timelines and media are there, and the name and folders are right. |
| 2 | In **Logiciels**, allow the workstations to free archived projects, and publish. Archive the project again while one machine is off with a new file, and open in Resolve on none. | The page says what will happen. The machine that is on empties itself within some minutes. The other does it once back, keeps the new file and names it. |
| 3 | Delete its content with the depot off, then turn the depot on. | The space comes back, and a file shared with another project is still there. |
| 4 | Lose the server on purpose: rebuild it with [its guide](../packaging/server/README.md#restoring-a-lost-server), from the NAS and the recovery code. | The machines come back by themselves, and so does the shared library. |
| 5 | Plan a change of version ten minutes ahead, with real installers, on machines that do not matter. Leave one Resolve open, and one machine off. | The page names the open Resolve, and nothing goes on until it quits. The machine that was off is held, then installs. Note what Resolve asks before it upgrades the library, how long it takes, and whether the page notices the end by itself. Run the self-test again. |
| 6 | Go back with [these steps](../packaging/server/README.md#going-back). | The library of before the change. |

#### Session 7: two homes (two hours, with someone else)

| | Do | Expected |
|---|---|---|
| 1 | Set `BANC_CACHE_QUOTA_GB`, turn the depot off, add a proxy, press **Vérifier avant d'éteindre** and turn the computer off when the window says so. Later, turn the depot on. | The other home gets the proxy. A while later the web admin shows no file waiting. |
| 2 | Edit together in the same project for two hours. | Note the latency shown, and any cut. |
| 3 | In the container of the server: `banc-check-udp`, before and after its redeployment. | UDP works, and both services see the same port. If not, note its words: the links stay relayed, as before. |
| 4 | On each machine, with the project open: `banc status`, then `banc doctor`. Again right after a redeployment of the server, with every machine on. | The server and the other machine are `direct`, with a latency below that of the relay. If not, a reason. |
| 5 | With the project open, move a laptop to the hotspot of a phone, then back. Another time, let it sleep for ten minutes. | Resolve keeps the project, or note what it says. `banc status` says `direct` again within half a minute, or why not: many phone networks allow no direct link. |
| 6 | Put the image of the depot of this version on the NAS. From another network, open a link in Chrome, Firefox, Edge and Safari on a Mac. Then look at **Liens**. | The video starts at once. The list says **directement depuis le NAS**, or **par le serveur** if a router allows no direct link. |
| 7 | The same on a real iPhone, on Wi-Fi then on the phone network: play, jump, step to a frame and comment on it, full screen, with H.264, HEVC and a `mov` from Resolve. | The same as on a computer. Note the version of iOS, which way was used, and the time before the first picture. |
| 8 | On the iPhone, lock the screen for a minute during the video, then come back. Another time, go from Wi-Fi to the phone network. | The video goes on, without the page being loaded again. |
| 9 | While a video plays, publish a large rush. Cut the link, then turn **Envoyer les vidéos directement depuis le NAS** off with another link open. | The rush arrives at its usual speed. The cut video stops once it has played what it had received. The other one goes on, through the server. |

#### Session 8: one real day

Edit for one day on a copy of a real project, with Banc and without thinking about it. Compare the timelines with the original in the evening. Then only, use Banc for a project that matters.

#### Session 9: a shoot (half a day, with a camera that makes proxies)

| | Do | Expected |
|---|---|---|
| 1 | On a laptop without Resolve, join the team, press **Copier une carte** and choose the card of the camera. | No question for the first card. The window says where the card went: right day, right camera. With a second camera of the same model, Banc asks which one it is, with the first one filled in. |
| 2 | Keep `banc list-card` of each camera that you have. | The proxies are in a place that [the table](cameras.md) knows. If not, the list is what is needed to add it. |
| 3 | Look at another workstation during the copy. | The first proxies arrive while the rushes are still being copied, and make clips in the open project. |
| 4 | The same through the hotspot of a phone, with **N'envoyer que les proxys pour l'instant**. Restart the laptop, then press **Envoyer les rushes**. | The rushes are counted as not sent, also after the restart. The card says **Ne formatez pas** until the NAS has everything. |
| 5 | Choose the home folder, then a card of a camera that Banc does not know. | The first is not copied. The second is asked about, then copied whole. |
| 6 | Without a connection, copy a card and change its camera. | The folder follows, and the card leaves from its new place. |
| 7 | On the laptop of a camera assistant, plug in two cards, press **Copier une carte** once, and leave the window open. Do it on a Mac, a PC and a Linux workstation. | Banc finds both and copies them one after the other. macOS may ask once whether Banc can read removable volumes. A USB key and an external disk are left alone. |
| 8 | Wait for a card to become safe with the window behind another program, then with the window closed. | A notification each time. The sound only with the window open. |
| 9 | Fill the disk until the page offers **Libérer de la place**, format the cards, then press it. | Only the safe cards are named. Their files are on the NAS, and the others have not moved. |
| 10 | `banc read-clip <file>` on a clip of each camera that you have, on its card, with the files beside it. | What the camera shows on its own screen: model, lens, ISO, shutter, iris, timecode. No position and no serial number. Note what is missing or wrong: it goes to the next AI session. |
| 11 | In the project, **Médias**, look for a rush by its name, its day, a lens and a time code. Click it. On a Mac, a PC and a Linux workstation. | The clip plays from its proxy, and one can move in it. A clip that the window cannot read says so. Note which formats play on which system, Linux above all. |
| 12 | Press **Montrer le fichier**, on each system. | The folder opens with the file selected. |
| 13 | Let a new card come into Resolve, and open the metadata of a clip. Do it again with a clip whose scene you typed. | The empty fields have what the camera wrote. What you typed stays, and the picture looks the same as before. |
| 14 | On the laptop, find a clip, press **Bonne prise** and write a note, once online and once without a connection. Open the project in Resolve on another workstation, with a flag and a comment of your own on a second clip that also gets a note. | Within 5 minutes the first clip has a green flag and the note in its comments. The second keeps what you typed. |
| 15 | Open **Rapport**, press **Imprimer ou PDF** and make a PDF, then **Tableau CSV** and open it in a spreadsheet. On a Mac, a PC and a Linux workstation. | The sheet is white, without the side bar, and its figures are those of the cards. The table opens in columns, with its accents. |
| 16 | Open **Plans**, go to an earlier day, open a clip, go on with the arrows, close it. On a Mac, a PC and a Linux workstation, with cards of each camera. | Each clip that the window can read has its image. The list comes back at the same place. Note the formats without an image. |

### Decisions

| | Question | Needed for | Used if nobody answers |
|---|---|---|---|
| A | The shared library needs one manual paste per workstation. Accept it? | 5.3 | Yes. The other ways rely on formats Blackmagic does not document. |
| B | Buy the Apple Developer ID and a Windows signing certificate? | 7.2 | Answered 2026-12-22: not before the product works. 7.2 waits, and new installations keep their warning. |
| C | Which projects does Banc see? | 4.1, 4.4 | Answered 2026-12-22: only those of the shared database connected in Resolve, never those of the local database. Reservation mode is dropped with it. |
