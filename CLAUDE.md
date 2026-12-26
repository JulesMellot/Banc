# Banc

Banc (working name) sets up the DaVinci Resolve workstations of an editing team. A central server on a VPS describes what each workstation must have. An agent installed on each machine (Mac, Windows, Linux) checks the workstation, installs what is missing, fetches proxies on demand, opens projects (shared, in Resolve collaboration) and sends renders to a dedicated machine. A NAS acts as the permanent depot for files.

The specification is in `docs/PLAN.md`. The work left, cut into lots, is in `docs/ROADMAP.md`. Before any task, read the lot and the sections of the plan it cites. Do one lot at a time, and start it only when the lots it needs are merged.

## Non-negotiable principles

- The user installs an application, pastes a URL and a key (or clicks an invitation link), and that's it. Any feature that requires one more manual step must be flagged before it is coded.
- No VPN. Machines identify themselves by their iroh public key and connect outbound. No inbound port on workstations or on the NAS. The VPS only exposes 443 (API + iroh relay).
- Peer-to-peer first. A file is fetched from a directly reachable machine (workstation or depot) before the VPS cache or relay. The VPS coordinates; it only carries media as a fallback. This holds for a browser too: an export for which a link exists goes from the depot to the browser, and through the VPS when that fails.
- Minimal, measured and maintained resource usage:
  - agent service at rest: under 15 MB of RAM, CPU at 0% outside an ongoing action;
  - session helper (system tray icon): under 10 MB;
  - interface window: started on click, process ended when it closes;
  - server: must run on a VPS with 2 GB of RAM with PostgreSQL alongside.
- At rest while Resolve is closed: no polling and no scan. A notice of the server or a connection that comes back starts one synchronization, then rest again; requested actions and transfers in progress go on. While Resolve is open on a Banc project, light monitoring is allowed: consolidation, modified media, render queue, proxy generation. The table in section 10 of the plan is authoritative.
- Everything that enters a project is published, however it got there. Banc catches up behind the user instead of imposing a procedure on them.
- The VPS cannot make workstations run anything. The manifest is signed with the admin key, kept on the admin's workstation. The agent refuses any unsigned manifest, package or update. Never add a path through which the server triggers a command on a workstation without a signature.
- Banc never deletes a published file without an admin action, and never frees a local file that the depot has not confirmed.
- No virtual disk, no kernel extension, no FUSE. The Banc volume is a real local volume (APFS on Mac, drive letter on Windows, mount point on Linux).
- Internal tool: company machines, salaried editors, Resolve Studio everywhere. No guest mode, except a link that shows one export to someone without an account, and nothing else.

## Stack

- Stable Rust, 2021 edition, Cargo workspace.
- Runtime: Tokio. The agent uses a `current_thread` runtime.
- Peer-to-peer networking: `iroh` 1.x (connection by public key, NAT traversal, relay). Self-hosted relay on the VPS with `iroh-relay`.
- File transfer: an in-house protocol over iroh streams with BLAKE3 and streaming verification (`bao-tree`), see the phase 3 decisions.
- HTTP server: `axum`. Database: SQLite through `rusqlite` (`bundled` feature) and `rusqlite_migration`.
- Interface: Tauri 2, Svelte + TypeScript frontend. Native system tray icon with `tray-icon` + `tao`, no web view.
- System services: a systemd unit, a launchd property list and `windows-service`, written by `banc_platform::service` (the `service-manager` crate was dropped in phase 1, see the decisions).
- Secrets: `keyring-core` with the macOS and Windows stores, owner-only files for the service on macOS and Linux. Signatures: Ed25519 through `iroh-base` (`ed25519-dalek` underneath). Updates: `banc_agent::update`, signed releases.
- Logs: `tracing` + `tracing-appender` with rotation.
- Resolve bridge: embedded Python scripts, run by the session helper only when it needs to talk to Resolve.

## Workspace

```
crates/
  banc-proto/       shared messages and types (serde)
  banc-platform/    all OS-specific code (paths, services, elevation, fonts)
  banc-blobs/       hashes, local store, transfer, source selection
  banc-backup/      sealed backup of the server: encryption and content
  banc-resolve/     version detection, Python script calls, fake for tests
  banc-tunnel/      TCP tunnel over iroh (PostgreSQL)
  banc-link/        direct links with no open port: public address, return to direct,
                    how each link travels
  banc-viewers/     an export straight from the depot to a browser (WebRTC), only in the depot's image
  banc-agent/       binaries: system service (installs, transfers, tunnel), and `banc`,
                    the command for a terminal
  banc-session/     binary: system tray icon + Resolve bridge, in the user session
  banc-server/      binary: API, admin, iroh relay, cache, render queue
ui/                 web admin, window frontend, page of the invitations and home page (Svelte); ui/src-tauri is the Tauri
                    window, a separate Cargo workspace (it needs webkit2gtk on Linux)
resolve-scripts/    embedded Python scripts
migrations/         server SQL
dev/                development configuration
packaging/          pkg, msi, deb/rpm, Docker image (server and NAS depot)
docs/               PLAN.md (specification), ROADMAP.md (work left), technical notes,
                    guides/ (for editors and the admin, in French)
```

## Commands

Details, with the tools to install, are in `docs/development.md`.

- `cargo xtask check`: the same checks as CI on every PR. Steps: `fmt`, `architecture`, `clippy`, `cross-clippy` (macOS and Windows code, from Linux), `tests`, `migrations`, `frontend`, `app`, `python`, `deny`, `secrets`, `commits`. `cargo xtask check clippy tests` only runs the steps listed. The `app` step builds the Tauri window: on Linux it needs the WebKitGTK packages (`docs/development.md`).
- `cargo xtask dev-server`, `cargo xtask dev-agent`, `cargo xtask dev-ui`, `cargo xtask dev-app` (the server serves `ui/dist`: run `pnpm build` in `ui/` first, or use `dev-ui`, which proxies `/api` to the server; `dev-app` needs `dev-ui` running)
- `packaging/server/smoke-test.sh`: checks the server's Docker image and Compose setup locally (ports 80 and 443 free)
- `packaging/depot/smoke-test.sh`: a server and a depot in containers, a published file found in the depot
- `packaging/server/collaboration-test.sh`: three workstations in one project, with a simulated Resolve, directly and through the relay
- `packaging/server/restore-test.sh`: a server lost, then rebuilt from the depot's backup alone
- `cargo xtask bundle-app`: the window with the agent and the session helper beside it, as an installer (ad-hoc signed on macOS; `.deb` and `.rpm` on Linux, built in containers). `--version` numbers it, `--payload <dir>` also writes the files of an update
- `packaging/linux/smoke-test.sh --build`, then `packaging/linux/smoke-test.sh el8 debian`: the Linux packages installed, updated and removed in containers
- `cargo xtask next-version`: the version the commits since the last tag call for
- `cargo xtask update-e2e --build`, then `--run` with administrator rights: a real update on this machine, through the system service
- `cargo nextest run --workspace` for the tests alone
- `cargo xtask schema` after adding a migration, then review the diff of `migrations/schema.sql`
- `cargo xtask dist`: release binaries for the current machine in `dist/<target>/`, `--target <target>` for another target.
- `dev/direct-links.sh`: direct links, cuts and returns between simulated routers, on Linux, in about two minutes
- `dev/direct-video.sh`: an export watched in real browsers, straight from the depot and through the server, between simulated routers (needs Playwright)
- `cargo xtask idle-bench`: memory and CPU at rest on Linux, the agent alone, the agent enrolled and connected, the session helper
- `cargo xtask hooks`: enables the `commit-msg` hook

## Status and decisions

Phase 0 is done. Prototypes P1 and P2 are answered in `docs/prototypes.md` (Mac and Windows, 2026-12-10). Phase 1 is coded and tested in CI; its acceptance criteria still need the hand test on a Mac, a Windows PC and a Linux workstation (`docs/phase1-checklist.md`). The detailed status is at the top of `docs/ROADMAP.md`; the server is described in `docs/server.md`, the workstation side in `docs/workstation.md`.

- **Rust toolchain pinned** in `rust-toolchain.toml`, so that clippy does not change its mind between two runs. Dependabot proposes version bumps.
- **Dependency versions** declared once, in `[workspace.dependencies]` of the root `Cargo.toml`.
- **Command line** of the three binaries with `lexopt`, not `clap`: the agent counts its bytes. `clap` is reserved for `xtask`.
- **Logs**: `banc_platform::logging`, one file per day. The write queue is limited to 1,024 lines; the default cost 4 MB at rest.
- **`tracing` without the `#[instrument]` macro**: it pulls in `tracing-attributes` and more proc-macro code. iroh already brings `syn` 3 next to `syn` 2 (skip in `deny.toml`); do not add a third reason to keep both.
- **Migrations**: `migrations/NNNN_name.sql` files, embedded in `banc-server`. `migrations/schema.sql` keeps the resulting schema and CI compares it. `0001_enrollment.sql`: admins, sessions, team admin key, invitations, machines, events.
- **Server configuration**: `banc_server::config`, commented example in `packaging/server/banc-server.toml`. An unknown key is refused.
- **Design of the interface** (`ui/DESIGN.md`): read it before any change of a screen or of a text. One window (`ui/src/app`) and one web admin (`ui/src/admin`) on a common base, `ui/src/styles.css`, the only file with colors. One main action per screen, no button for what Banc does by itself, and what is shown is decided by tested functions in `ui/src/lib`. "Vous pouvez la formater" is only for a card in the state `safe`; everything else, even unknown, says "Ne formatez pas". A text of `fr.json` agrees with its number through `{n|un|plusieurs}`, except those that Rust reads (`notice.*`, `tray.*`, `queue.failed*`).
- **TypeScript 6**: `svelte-check` and `typescript-eslint` do not accept version 7 yet.
- **Commit scope** optional for the `docs`, `build`, `ci` and `chore` types. `Refs:` line required. Dependabot commits exempt.
- **Interface text** in `ui/src/lib/i18n/fr.json`, read through `t('key')`. Server error codes map to `error.<code>`.
- **Python scripts**: Python 3.7 syntax, since workstations may have any Python 3.
- **Protection of `main`**: `.github/rulesets/main.json`, to be imported into GitHub. Required checks: `PR ready` and `PR title`. A PR only waits for the fast checks; `full.yml` (macOS, real updates, idle measurement) runs after the merge and gates the release. The full CI is only for releases: do not put the `full-ci` label on a PR unless the user asks. See `docs/ci.md`.
- **Languages**: everything in English, with two exceptions, in French: the values in `ui/src/lib/i18n/fr.json`, which are the interface text (its keys are in English), and the two user guides in `docs/guides/`. The home page alone also exists in English: its `site.*` texts are in `fr.json` and in `en.json` beside it, with the same keys, compared by a test. Change both. The window, the web admin and the page of an invitation stay in French. In the guides, bold is kept for the exact texts of the interface: `ui/src/lib/i18n/guides.test.ts` compares them with `fr.json`, and checks links and pictures. A change of a button or a behavior changes the guides in the same PR.

Phase 1 decisions (server side):

- **iroh 1.7** (QUIC through `noq`, not `quinn`), `tls-ring`, `presets::Minimal`: no n0 relays, no n0 DNS. One exception, for an address and never for traffic: see direct links, in the phase 8 decisions. Key types come from `iroh-base` (`banc_proto::keys` re-exports them): one Ed25519 implementation for machine keys, admin key and signatures.
- **Signatures** always go through `banc_proto::keys::sign` / `verify`, with a domain label (`banc/enroll/1`, `banc/admin-key/1`). Phase 2 adds `banc/manifest/1`. A signature for one purpose is never valid for another.
- **Enrollment over HTTPS**, signed with the machine key. The relay and the control channel only accept enrolled keys, so an unenrolled machine has nothing but HTTPS.
- **Control channel**: one iroh connection per agent, ALPN `banc/control/1`, length-prefixed JSON frames (64 KB max), heartbeat every 5 minutes. The server can push on it later; it carries data, never commands.
- **Relay** run inside the server (`iroh-relay` with the `server` feature), with an access check against the `machines` table. The server joins it through its local address, agents through the public URL.
- **Server in Docker**: one image, `ghcr.io/julesmellot/banc-server` (amd64, arm64), published from `main` by the `Server image` workflow and never compiled on the server, because a 2 GB VPS cannot afford the fat LTO build. `docker-compose.yml` at the root deploys it from the public Git repository on Coolify or Dokploy, with nothing to fill in. `packaging/server/README.md` has the steps; `packaging/server/compose.yaml` is the plain VPS setup, with Caddy for TLS.
- **Public address learned**: without `public_url` in the configuration, the server keeps the HTTPS address of the request that creates the first admin (`server_settings` table). That request carries the setup token, so an outsider cannot choose the address. `BANC_DOMAIN` overrides it.
- **One HTTP port**: the API port also forwards the relay's paths to the relay's local listener (`banc_server::relay_proxy`), since a hosting platform routes one domain to one port. UDP 443 is optional, Coolify's proxy may hold it: without it, agents reach the server through the relay.
- **Installers** come from the `Bundles` workflow (GitHub runners), called by `Release`: the Mac and Windows windows cannot be cross-compiled from Linux. Ad-hoc signed on macOS until phase 7.
- **Server key in a file** (`data_dir/server.key`, 0600, written by `banc_platform::fs::write_private`): no keychain on the VPS. Workstation secrets follow the machine key decision below.
- **First admin** through a one-time token written to `data_dir/setup-token`, never logged.
- **Admin passwords** argon2id (crate defaults), sessions of 12 hours, token hash only in the database. Optional TOTP, delays after failures and known browsers: see [admin sign-in](docs/server.md#admin-sign-in). Any new check of an admin password goes through `banc_server::throttle`. A password that a person chose never sets `reset_hash`, which skips the delays. Hidden input in a terminal: `banc_platform::terminal`.
- **Invitation link** (`banc_proto::invite`, `ui/src/invite`): a static page on GitHub Pages, with the invitation in the fragment, never served by a Banc server, which could swap the installer. The server only gives its address after it found the page there. Whatever reads a link accepts `https://` and `banc://`, and `crates/banc-proto/tests/invitations.json` keeps Rust and TypeScript in agreement. Never log an invitation, and read the clipboard only for a click (`banc_platform::clipboard`). See [the server](docs/server.md#the-page-of-an-invitation).
- **Invitation key to copy**: `<token>-<fingerprint>`, both base32. Fingerprint: 16 bytes of a BLAKE3 key derivation of the admin public key.
- **No `users` table yet**: the invitation carries the user's name and person role, copied to the machine. A table will come when a user needs several machines or permissions.
- **`cargo deny`**: BSD-2-Clause, BSD-3-Clause and ISC allowed, CDLA-Permissive-2.0 for `webpki-roots` only. Duplicate versions and two "unmaintained" notices from the iroh tree are listed with their reason in `deny.toml`.
- **Integration tests** with clippy's `unwrap_used`: an integration test file starts with `#![cfg(test)]` so that its helper functions count as test code.

Phase 1 decisions (workstation side):

- **The agent is enrolled through its local endpoint** (`banc_proto::local`): a Unix socket (`/run/banc/agent.sock`, `/var/run/banc/agent.sock`) or the named pipe `\\.\pipe\banc-agent`, open to every local user. Two requests only: status, and enrollment, which works on a machine without a team or one the server has revoked (with a new invitation and a new machine key). The window, the tray icon and `banc-agent enroll` (depot, tests) all go through it.
- **The agent checks the server's admin key against the invitation's fingerprint** before storing anything. A refusal leaves no file and no key.
- **Machine key** in the secret store under `machine-key`: `/Library/Application Support/Banc/secrets/` (root, 0600) on macOS, Credential Manager of LocalSystem on Windows, `/var/lib/banc/secrets/` (root, 0600) on Linux. The macOS System keychain ties an entry to the exact program that created it, and without an Apple certificate every update is another program: the machine would lose its identity at each version. To reconsider with the Developer ID certificate of phase 7. With `--state-dir` (development, tests), files in that folder.
- **Service registration without `service-manager`**: a unit file, a plist and one SCM call did not justify `plist`, `dirs`, `which` and `xml-rs` in the agent. `windows-service` also provides the SCM dispatcher; `--service` runs the agent under it.
- **The window is its own Cargo workspace** (`ui/src-tauri`, `exclude` in the root `Cargo.toml`), with its own `Cargo.lock` and `deny.toml` (MPL-2.0 allowed crate by crate for the web engine's CSS parser). The same frontend is the web admin in a browser and the window in Tauri (`inWindow()`).
- **Admin key**: generated by the window, kept in the user's keychain under `admin-key`, written down as a **recovery code** (Crockford base32, 11 groups of 5, 2-byte checksum) rather than a word list, which would have needed a word list license. The admin types the last group back before the key is stored.
- **Elevation** (`banc_platform::elevate`): the window installs the service once, through the OS's own administrator prompt (osascript, UAC, pkexec).
- **Tray icon** (`banc_platform::tray`, feature `tray`): `tray-icon` + `tao` on macOS and Windows, D-Bus on Linux (see the phase 7 decisions).
- **Interface text outside the web frontend**: the session helper reads the same `fr.json` (`include_str!`).
- **Release profile optimized for size** (`opt-level = "s"`, fat LTO), except argon2, blake2 and blake3: the agent's code pages count in its resident memory. Agent binary 13 MB to 7.5 MB, enrolled agent 14.1 MB to 10.2 MB. On Linux the agent turns transparent huge pages off (`process::use_small_pages`): 2 MB less at one start out of three. Never in a program that starts Resolve.
- **iroh keep-alives**: a connected agent wakes up about twice a minute (QUIC keep-alive every 5 s per path, relay ping every 15 s), 0.03% CPU. iroh's defaults are kept: they keep NAT mappings open for phase 3's peer-to-peer. `QuicTransportConfig` is the knob if it ever matters on laptops.
- **Automatic updates** (`banc_agent::update`): every hour the agent reads `update.json` from the GitHub releases, signed with the release key (domain `banc/update/1`, public half in `crates/banc-proto/release-key.pub`, private half in the `BANC_RELEASE_KEY` secret of the repository). Only a strictly newer version is accepted. A new version is announced in the window and the tray icon and waits for a person to agree (`Request::InstallUpdate`, decided 2026-12-22 because silent updates looked like a broken installation); a depot installs it without asking. Files are checked with BLAKE3, wait for Resolve to close, and are installed by a copy of the old agent running outside the service, which puts the old version back if the new one does not answer within 2 minutes.
- **Releases are automatic** (`.github/workflows/release.yml`): a merge into `main` whose title is `feat`, `fix`, `perf` or `refactor` publishes a version. The number lives in the `vX.Y.Z` tags and reaches the programs through `BANC_VERSION` at build time: `Cargo.toml` stays at `0.0.0`, and a `0.0.0` build never updates itself.
- **Always running**: `banc_platform::service::keep_running`, called at every start of the service, makes the service restart after a failure and starts the tray icon at login (a launchd agent on macOS, the `Run` key on Windows). The window stays a process that ends when it closes.
- **launchd keeps the property list it has read**: a change of the list only counts once the service is loaded again. `banc_agent::reload` does it once per version, at a quiet moment, through a job of its own. See [the workstation](docs/workstation.md#a-list-that-launchd-keeps).
- **Resolve edition unknown until Resolve answers**: Studio installs as "DaVinci Resolve" on macOS and Windows, so the installed files cannot tell it from the free edition. `ResolveInstall::edition` is `None` rather than a guess.
- **`cargo deny`**: tao lists GTK for Linux although it is only a macOS and Windows dependency here; the gtk tree is skipped with that reason.

Phase 2 decisions:

- **Manifest** (`banc_proto::manifest`): the exact signed bytes travel with their signature (domain `banc/manifest/1`), and nothing is read before the signature is checked against the admin key recorded at enrollment. An older version than the one applied is refused. The Resolve edition is not part of it: the installed files cannot tell it.
- **Comparison with the workstation** (`banc_agent::packages`): pure decisions. Banc removes only what it installed, leaves someone else's install in place, imposes only required packages, and changes nothing while Resolve is open.
- **Publication in two places**: the web admin uploads files and edits an unsigned draft; the window reads that draft, shows it, and signs the copy it holds in Rust, never something sent back by the page. The private key therefore stays out of the browser, and a compromised server cannot get something signed without the admin seeing it.
- **Delivery over iroh** (`banc_proto::packages`, ALPN `banc/packages/1`): the handshake proves the machine key, so agents need no HTTP credential. The server only serves the latest manifest and the files it lists. Files are kept under their BLAKE3 hash in `data_dir/packages`.
- **Installation** (`banc_agent::install`, `banc_agent::sync`): `copy` unpacks a `.zip` next to its destination then renames, and puts the previous version back on failure. A file or folder Banc did not install is never replaced: identical content is left alone, anything else is reported as a conflict. Installers run with fixed silent arguments, those of `exe` and `run` being signed in the manifest.
- **Removing an installer's package**: `pkg`, `msi`, `exe`, `deb`, `rpm` and `run` are left installed when the manifest drops them, because only the vendor knows what they wrote. Banc logs it and forgets the package.
- **Fusion templates and scripts go in the all-users folders**, since the service has no user session. These paths, like the rest of section 11 of the plan, still have to be confirmed on real machines.
- **Package detection rules** (`banc_proto::detect`, `banc_platform::detect`): they only read, and only hold work back. The record of what Banc installed is believed first, then the rules, then the person who confirmed a manual package. An unknown rule means "no rule" for its package when a manifest is applied, and is refused when it is signed: keep both. A new state of a package goes in `PackageReport::found`, not in `PackageState`, which older servers read. See [the workstation](docs/workstation.md#packages-installed-without-banc).
- **Installer of Resolve** (`banc_agent::resolve_install`, `banc_server::uploads`): one per system in the signed manifest, uploaded by the admin, never shipped or fetched by Banc. A person clicks, Resolve is closed, the version found decides. The attempt is written before the launch, so nothing starts again alone. See [the workstation](docs/workstation.md#the-installer-of-resolve).
- **Signing without a password**: the window reads the draft with a request signed by the admin key (`DraftRequest`, domain `banc/manifest-draft/1`, 5 minutes of clock tolerance) and publishes with the manifest's own signature. The web admin saves an unsigned draft, and its "Publier" opens `banc://publish`, which carries nothing: the window fetches the draft, shows it, and only a click signs it.
- **Update status** (`banc_agent::update::Monitor`): the window shows what the update is doing and why it failed, `Request::CheckUpdate` looks for a version at once, and `Request::InstallUpdate` gives a failed version another chance. A hand-over that never takes over is reported instead of waiting forever.
- **A silent service is not a missing one**: the window only offers the installation when `banc_platform::service::is_installed` says no. Otherwise it waits for the restart (`silence` in `ui/src/lib/agent.ts`). On macOS, `service::stop` waits until launchd has let go of the job, since a `bootstrap` right after `bootout` can be refused.
- **An agent replaced by hand restarts itself**: dragging a new `Banc.app` replaces the files, not the running service. The agent compares its program's date at each local status request (the tray icon asks every minute) and exits, and the service manager starts the new one. For agents too old to do this, the window offers to restart the service.
- **Opening projects**: `WorkstationReport::can_open_projects` is the gate, shown in the window and the admin. Phase 4 calls it when projects exist. Banc does not download the Resolve installer yet.


Phase 3 decisions:

- **Transfer protocol of its own** (`banc_blobs::transfer`, ALPN `banc/blobs/1`) on `bao-tree` 0.17, not `iroh-blobs`: the latter is still at 0.x (0.105) and its file store needs `redb` and a multi-threaded runtime, which the agent does not run. `bao-tree` comes without its default features (they pull in `genawaiter` and `syn` 1).
- **Groups of 16 KiB** (`BLOCK_SIZE`): the outboard keeps one pair of hashes per group, 0.4% of the file, and a transfer verifies and resumes at that grain. The hash is the plain BLAKE3 of the file, the same as the manifest's.
- **Agent boundary**. `banc-agent publish` and `fetch` keep user paths in the unprivileged CLI. The service holds private verified copies per machine identity, except for the files of the volume. The depot follows catalog notices and catches up on reconnect. Access is team-wide. See [peer files](docs/peer-files.md).
- **Diagnostics**. The server advertises `services` in the welcome. Extra authenticated streams carry typed diagnostic batches and catalog calls. Keep event names in `banc-proto` and French labels in sync. Only allowlisted fields leave the process. See [team diagnostics](docs/diagnostics.md).
- **Direct store imports**: importing a project file writes only its outboard and a record (size, date) in the store. A different size or date makes the record void. The sender checks each group against the outboard before sending it, so a file damaged on its disk is reported, not spread.
- **Files of the volume held in place** (`Store::adopt`, `banc_agent::files::in_place`): the service keeps no copy of a project file. It opens files of the volume only through `banc_platform::volume::open_file`, which follows no link, and only for a caller that gives their hash. Never open a volume path another way in the service. A private copy goes only once the project file is verified.
- **Shared projects** (`banc_proto::project`, `banc_server::projects`, `banc_agent::project`): the class of a file follows from its path and is never stored. The server arbitrates revisions: a commit carries the revision it started from, and a late one gets a derived name. See [projects](docs/projects.md).
- **The synchronization runs as the user**, in `banc-agent project sync`, never in the service: the window starts that program and reads one JSON object per line. The decision per path is a pure function (`decide`). It never deletes a project file, and a file deleted on a workstation comes back unless it was freed.
- **Automatic synchronization** (`banc_session::sync`): the session helper decides when, from pure rules (`plan`), Resolve open or not, and runs `banc-agent project sync --automatic`. The server only sends a project number, and the service only repeats it to `NextChange`. See [projects](docs/projects.md#without-anyone-asking).
- **Paths from the server are data to check**: `valid_path` on both sides refuses anything that leaves the project, is hidden, or does not exist on one of the three systems.
- **Banc volume** (`banc_platform::volume`): created by the service at the first synchronization, so no extra step and no administrator prompt. The local endpoint takes no path for it: a local user cannot make the service write somewhere else. macOS turns ownership off so that a standard account can write. Written from P1, not run on real machines yet.
- **No more prototypes** (2026-12-22): P3 to P12 are dropped. Section 12 of the plan gives the choice made for each unconfirmed Resolve behavior, and its fallback.
- **The volume is known by its identifier** (`banc_agent::volume`), never by its path alone: an unplugged disk can leave an empty folder. Check with `banc_platform::volume::is_present` (user programs) or `Keeper::is_there` (service), never `is_dir`. See [projects](docs/projects.md#an-unplugged-disk).
- **PostgreSQL tunnel** (`banc_tunnel`, ALPN `banc/tunnel/1`): the server's `collaboration.postgres` is the only destination and the protocol has no field for one. The agent listens on `127.0.0.2:5432` before Resolve starts, because Resolve tries its last library once, and answers only while Resolve runs. It looks for Resolve every 10 s, and at each connection, only when the server has a database. See [the workstation](docs/workstation.md#shared-library).
- **Depot image** (`packaging/depot`): the agent without `--service`, so it never updates itself, as user 10001, with state and files in one volume. It is a tag of the server's package (`latest-depot`) and a target of `packaging/server/Dockerfile`. `BANC_INVITE` is read only while the volume holds no enrollment. No open port. See [the guide](packaging/depot/README.md).
- **Resume**: a download writes only verified groups, and saves its progress every 64 MB and when it stops, data synced before the record. One request per stream; the receiver says which ranges it lacks.
- **Retired files and renaming** (`banc_server::history`, `decide_retired`): a retired file keeps its row, revisions and content, and no workstation deletes it. A project's `name` is its folder and never changes, because Resolve's paths contain it: show `title`, use `name` for everything else. See [projects](docs/projects.md#history-restoring-retired-files).
- **Freeing space** (`banc_agent::project::free`, `banc_server::release`): the only code that deletes project files, on a person's choice, as the user. The live proof of a depot first, which is enough alone, also for a rush; then the server withdraws this machine in one transaction, then `banc_platform::volume::remove_file`. Never delete a project file another way. See [projects](docs/projects.md#freeing-space).
- **Several sources** (`banc_blobs::shares`, `banc_agent::files::sources`): pure rules say who gives what, the path iroh reports gives the order (local network, direct, relay). Uploads outside the local network are held to half of the line, measured on the files being sent, except on a depot. See [peer files](docs/peer-files.md#several-sources).
- **VPS cache** (`banc_server::cache`, ALPN `banc/cache/1`): off without a quota, and never a copy: keep it out of `peers`, of the locations and of every proof. The server alone decides what enters, from the paths. A file leaves only with a `Proof` from a depot asked at that moment. See [the server](docs/server.md#file-cache).

Phase 4 decisions:

- **Resolve bridge** (`banc_resolve::bridge`): one trait, one Python process per call, one background observation a minute. Each new behavior goes through both bridges' contract tests and a check in `bridge_check.py`. While Resolve renders it hides its library: follow a project by an identifier known before (`Watch::team_project`), change nothing but the stop of a render proven to be ours, and add a job only through `rushes.add_job`. A hidden library without a render is a dialog that waits (`DialogOpen`): never answer it, never count it as a failure. Make a timeline only after `timeline_name_is_free`, and start a render only after `rushes.settle`. See [the bridge](docs/resolve-bridge.md).
- **Resolve's preferences** (`banc_resolve::preferences`): written by `banc-session` only, both files or none. An unknown format writes nothing and shows the settings to make by hand. See [the preferences](docs/resolve-preferences.md).
- **Shared database only** (2026-12-22): Banc ignores the projects of a local Resolve database. The bridge withholds them (`Database::is_shared`).
- **Adding rushes** (`banc_agent::project::ingest`): as the user, a file gets its final name only once verified. "Two verified copies" is worked out at each look, never stored, and needs a live proof from the depot (`Request::AtDepot`), not the server's catalog. One folder per card (`CamA/Carte01`), numbered by Banc: in doubt a new folder, never two cards in one. Rushes right under `CamA/` come from older versions and stay there. See [adding rushes](docs/ingest.md).
- **Dropped files** (`banc_agent::project::sort`, `bring`): the sorting is pure and the only one, on the lists of `consolidate`. Every file is in one group or named as left out, and a guess says so. Nothing is copied before a person agrees to the plan shown (`mark`). Only `Kind::Card` is a whole card: never let a `loose` report allow formatting. See [adding rushes](docs/ingest.md#dropping-anything).
- **Opening in Resolve** (`banc-session open`): the server keeps Resolve's identifier of each project and lets one machine at a time create it. A project of Resolve is recognized by its identifier, never by its name. See [projects](docs/projects.md#opening-in-resolve).
- **Versions on the workstation** (`banc_session::versions`): follow from the one observation a minute, never from a new look at Resolve. In doubt a version is made, never skipped; an automatic one waits 15 minutes after the last. Two exports are never the same bytes: `banc_session::exports` compares the saved state, which only counts for a project that Resolve has closed. Restoring always makes a new project, linked to nothing. See [projects](docs/projects.md#versions).
- **Originals of a timeline** (`Bridge::sources`, `banc_agent::project::originals`): looking and fetching are two commands, and the second fetches what the first showed. Paths of Resolve go through `originals::inside`, which knows the forms of every system. Long lists go through standard input. See [projects](docs/projects.md#originals-of-a-timeline).
- **Consolidation** (`banc_session::consolidation`, `banc_agent::project::consolidate`): a copy is published before its clip is replaced, and the bridge compares every timeline before and after. One difference, or an end nobody saw, stops all replacements on this version of Resolve until a person resumes. Never replace the file of a clip another way than `Bridge::replace`. See [projects](docs/projects.md#files-imported-from-elsewhere).
- **Media of a project** (`banc-agent project media`, `banc_agent::project::media`): what is here and what is only elsewhere, by class and folder, for the tracks of the window. It only reads, and only when the window shows the project. Its figures inform: never use them as a proof that a file exists.
- **Rushes and proxies** (`banc_session::rushes`, `rushes.py`): on a click only, one job at a time, started by its identifier. Never start, change or delete a job of Resolve's queue whose timeline does not carry `rushes::TAG`. A proxy is rendered in `.banc/proxies/` and gets its place in `Proxy/` only once compared with its original. See [adding rushes](docs/ingest.md#into-resolve).

Phase 5 decisions:

- **PostgreSQL is optional** (Compose profile `collaboration`), at `banc-postgres:5432`, database and account `banc`, never a superuser. Its password is in the `banc-postgres-secret` volume. The image is a tag of the server's package (`-postgres-18`). Do not add a network to the `banc` service of `docker-compose.yml`: Coolify's proxy may pick the wrong one. See [the server](docs/server.md).
- **Joining the shared library** (`banc-session library`, `Bridge::join`): Banc never closes a project unasked, and never reports the other libraries. The password goes from the server to the window through the agent, on request, in `banc_proto::library::Password`. Never log it or store it. See [joining](docs/workstation.md#joining-the-library).

- **Presence is information, never a lock** (`banc_session::presence`, `banc_server::presence`): in memory on the server, expires after 3 minutes. It holds the one background observation of Resolve a minute: add to that call, do not start another. The folders of another system are kept (`Setup::keep`). See [projects](docs/projects.md#several-people-in-one-project).
- **The Resolves of a project reach each other** (`banc_proto::collaborators`, `banc_agent::collaborators`, `banc_tunnel::{peer, relay}`): a machine's address in PostgreSQL and its ports follow from its number and its system, by pure functions that both sides compute: never change them. The server gives the address, never the machine. The agent only leads to the ports of its own window on `127.0.0.1`, for a key of the team, while Resolve has the library. Never let a failure here stop the library. Two versions of Resolve in the library are named, never refused (`older_resolves`). See [the workstation](docs/workstation.md#between-the-resolves-of-a-project).
- **Changing the version of Resolve** (`banc_server::switchover`, `banc_proto::switchover`): a shared library only changes at the date of `Manifest::resolve_next`, which older agents ignore; `resolve` stays the version of today. The step the server gives is not signed: it may only hold a workstation back, never bring a version forward. Whoever opens a connection to the library passes `switchover::enter`. Nothing starts Resolve by itself during a change. See [the server](docs/server.md#changing-the-version-of-resolve).

Phase 6 decisions:

- **Renders made in Resolve** (`banc_session::renders`, `banc-agent project export`): Banc only reads the queue. Finished is 100%, no error and a file that no longer changes; an unknown queue is never an empty one. The pause of the uploads is said again every minute and expires by itself. See [projects](docs/projects.md#renders-made-in-resolve).
- **Render queue** (`banc_server::renders`, `banc_agent::renders`): a job is data, and a machine asks for it. The permission to render for others is on the workstation and only the agent checks it: never let the server, nor the role of render machine, stand in for it. Timelines and presets are names to compare, never paths. See [the render queue](docs/render-queue.md).
- **Renders of the queue** (`banc_session::jobs`, `renders.py`): only while Resolve is surely closed and `machine::is_unattended`; unknown is never idle. A version is rendered in a temporary project (`renders::TAG`) that everything else ignores. Banc closes or deletes only what `render-job.json` names, and never what a person opened. See [the render queue](docs/render-queue.md#doing-a-job).
- **Notifications** (`banc_proto::news`, `banc_session::notify`, `banc_server::news`, `banc_server::webhook`): what must not be told twice is written before it is shown. A card is announced on the depot's proof only. Comments on an export wait until their writer is done (`banc_server::review::told`). Names are arguments, never glued into a script, and escaped per service. The webhook's address never leaves the database, and its connections go only to checked public addresses. See [notifications](docs/notifications.md).

Phase 7 decisions:

- **Backups of the server** (`banc_server::backup`, `banc_backup`, `banc_agent::files::backups`): sealed for the admin key with HPKE before they leave, so neither the server nor the depot can read one. A backup is good once the depot has read it again and confirmed it: use `backup::last_good` and `backup::now`, never the date it was made. It is not a blob: never put it in the catalog or the store. The retention on the depot is a pure function, and the server cannot make it delete. Any new state that a rebuilt server cannot make again goes in the backup and in `restore`. See [the server](docs/server.md#backups-on-the-depot).
- **Monthly check of the depot** (`banc_blobs::check`, `banc_agent::files::check`): a damaged file is marked first, withdrawn, then fetched again. Its data is never deleted: it may be the only copy. See [peer files](docs/peer-files.md#monthly-check-of-the-depot).
- **Linux packages** (`packaging/linux`, `banc_agent::package`, `banc_platform::package`): the package manager writes `/opt/banc/package` and nothing runs from there; Banc runs `/opt/banc/bin`, which only `package-setup` and the signed update write. Never let one write the folder of the other, nor an older package replace a newer version. Removing or purging keeps `/var/lib/banc`. The unit is the package's: `service::install` writes no second one. The window is built twice, for WebKitGTK 4.0 (Rocky 8 and 9) and 4.1. See [the workstation](docs/workstation.md#linux-packages).
- **Tray icon on Linux** (`banc_platform::tray::linux`): StatusNotifierItem and dbusmenu, with a small D-Bus client of our own, because `zbus` brings proc macros and more memory. A missing bus or tray is normal: one try a minute, and the helper goes on. Never use it in the agent. On Linux `current_exe()` names a deleted file after an update: use `banc_platform::process::program()`.
- **The `banc` command** (`crates/banc-agent/src/bin/banc`, `banc_platform::command`): a front to the local endpoint, `banc-agent` and `banc-session`. It decides nothing and repeats every refusal; a new state or reason of the window gets its text there too. What deletes or installs asks, and without a terminal needs `--yes`. Its exit codes are fixed. The service puts it in place at each start, never over someone else's `banc`. See [the workstation](docs/workstation.md#the-banc-command).

Phase 8 decisions:

- **Can something be lost** (`banc_server::safety`): a line of the catalog is what a machine said, and `safety/rules.rs` alone says whether it counts as a copy. In doubt the answer is "we do not know", never "no". A new danger goes in `verdict` (`ui/src/lib/overview.ts`). A long read of the database goes through `AppState::read_apart`, never under the shared connection. See [the server](docs/server.md#can-something-be-lost-today).
- **What a depot holds** (`banc_server::depot`, `ui/src/lib/depot.ts`): read from what the depot already says, with no message to it. The state of a file is in `depot/rules.rs`, on top of `safety/rules.rs`: never a second rule for what counts as a copy. An offline depot is a memory, and the page says so first. See [the server](docs/server.md#what-a-depot-holds).
- **Archiving** (`banc_server::archive`): reversible, deletes nothing on the depot, refuses anything new. It empties the workstations by itself only with `Limits::free_archived`, signed in the manifest (`keep::put_away`): never on the word of the server alone. Work that comes late stays on its workstation and is named (`archived`), never dropped. The final version is made by a person, and `VersionMatches` tells whether the last one is enough. See [projects](docs/projects.md#archiving-a-project).
- **A project begun without Banc** (`banc-session existing`, `banc_session::existing`, `banc_agent::project::existing`): from a `.drp` only, on a copy, and the first files are only read. A doubt about a file is shown, never decided, and `Likeness::Unknown` is a doubt. Until a person agreed, `existing::claim` keeps the consolidation out of the project. See [projects](docs/projects.md#a-project-begun-without-banc).
- **Links to watch an export** (`banc_server::review`, `ui/src/review`): the only door for people outside of the team. A viewer's session opens one link: never answer it with a path, a project, a machine or a person, and never tell an unknown link from an ended one. No conversion, and nothing of the video on the disk of the VPS. A place is a frame number, never a time. A drawing is a list of strokes (`banc_proto::review`), never SVG nor HTML, and what a viewer types is only ever shown as text. The Tauri window is built with `build:window`, without this page. See [the server](docs/server.md#links-to-watch-an-export).
- **Video of a link straight from the NAS** (`banc_viewers`, `banc_server::review::direct`, `ui/src/lib/route.ts`): the way through the server is always the first and the fallback, and the viewer is never told. The page checks every group against the hash: never give the video element a byte of the depot before `bao.ts` accepted it. The depot answers only the server of its team, for one content, and stops when the server no longer says `Stay`. The outside services tell an address (`BANC_REVIEW_DISCOVERY`): never a TURN server. The feature `viewers` is for the depot's image only. The service worker keeps nothing and answers for the video alone. See [the server](docs/server.md#the-video-straight-from-the-nas).
- **Files of a project in Resolve** (`banc_session::rushes::import`, `banc_agent::project::importable`, `banc_server::in_resolve`): they come by themselves, once for the whole team. The server keeps the mark and gives the turn; it never asks a workstation to import. Take the turn, list, import, mark, in that order. Whatever publishes a file that already has a clip sets `Commit::in_resolve`. In doubt nothing is imported. See [adding rushes](docs/ingest.md#the-import).
- **Comments of an export in the timeline** (`banc_session::review`, `banc_resolve::review`, `review.py`): on a click, on the open timeline, after a look that changes nothing. A marker is Banc's by its custom data, a picture by the path of its file, a track by the picture on it: never by a name alone, and what a person changed is theirs. Everything else is compared before and after. A place that is not sure is asked or refused, never guessed. The PNG has the same bytes on every machine: a test holds its hash. Whatever renders for Banc goes through `review.hide`. See [projects](docs/projects.md#comments-of-an-export-in-the-timeline).
- **Home page** (`ui/src/invite/Home.svelte`): the page of the invitations when nothing follows `#`, and never for a damaged link (`pageState`). Same page, same policy: no request, and the language is the only thing kept. No link of the page may use a fragment. It presents Banc and nothing else: no form, no installer. See [the server](docs/server.md#the-home-page).
- **Direct links** (`banc_link`, `banc_proto::direct`, `banc-check-udp`): the relay is only for when a direct path fails, and nobody opens a port: never propose one. The server and the workstations ask an outside service for their public address, and nothing else: it must never become a relay, nor see a name, a key or a file (tested in `crates/banc-link/tests`). The names of the services come from the server (`BANC_ADDRESS_DISCOVERY`, `off` for none) and are checked, like every address it gives (`direct::callable`). Build an endpoint of the agent or the server with `Discovery::configure`, and follow each connection with `Links::follow`. The server must have sent to a machine before that machine learns its address: `Registry::new` sets `Discovery::called`, and every way to show it goes through `gather` and `admits`. The tries after a fall get rare but never stop (`plan`). `dev/direct-links.sh` tries it all between simulated routers: run it after a change here or of iroh. See [the server](docs/server.md#direct-links-with-no-open-port).
- **What a workstation keeps** (`banc_proto::project::Keep`, `banc_agent::project::keep`): everything, the proxies (default) or nothing, per project and per workstation, in `.banc/keep.json`. What a choice wants, frees and fetches is decided by pure functions there and shown by `ui/src/lib/keep.ts`. The choice is written without the lock, and a run ends with the last one. Freeing is weaker than the rule of a card: never use one for the other, and `ingest::awaited` holds back the files of a card not told safe. A download on a small disk goes through `has_room`. See [projects](docs/projects.md#what-a-workstation-keeps).
- **Erasing an archived project** (`banc_proto::erase`, `banc_server::erasure`, `banc_agent::files::erase`): signed by the admin key over the digest of the exact list. The depot checks both before the first file. Never delete a file of the depot another way, and never in the name of the server. Any new place that uses a content must be added to `erasure::contents`. See [peer files](docs/peer-files.md#erasing-on-the-depot).

## Commits and CI

Details are in section 15 of `docs/PLAN.md`. To be followed every time:

- GitHub runs the whole of `cargo xtask check` on every PR, on its own machines: do not repeat it here. Before a commit, run what is quick, `cargo xtask check fmt architecture python`, then clippy and the tests of the crates you touched (`cargo clippy -p <crate> --all-targets -- -D warnings`, `cargo nextest run -p <crate>`), or `cargo xtask check frontend` for `ui/`. Do not create a commit if one fails, and never bypass a check (`--no-verify`, an `#[allow]` added to silence clippy, a disabled test).
- Messages in the `type(scope): description` format, description in English starting with a verb in the imperative mood, 72 characters at most. Types: `feat`, `fix`, `refactor`, `perf`, `test`, `docs`, `build`, `ci`, `chore`. Scopes: `server`, `agent`, `session`, `blobs`, `tunnel`, `resolve`, `platform`, `proto`, `ui`, `scripts`, `packaging`, `ci`, `docs`.
- A commit does one thing. The message footer cites the phase (`Refs: phase 3`).
- Never push directly to `main`. One `type/short-topic` branch per task, then a PR whose title follows the same convention.
- A PR is only ready when all checks are green on GitHub. If a check fails, read its log, reproduce that check alone, and fix the cause.
- Once a PR is merged, delete the `target` folders of its worktree.
- Every new behavior comes with its tests in the same PR.

## Code rules

- Everything that depends on the OS lives in `banc-platform`, with `#[cfg(target_os = ...)]` grouped by module. No OS `cfg` anywhere else.
- No `unwrap()` or `expect()` outside tests and startup. Errors with `thiserror` in libraries, `anyhow` in binaries.
- Every action that modifies the workstation writes a line to the local log and reports to the server.
- A downloaded file is verified by its BLAKE3 hash before it is moved into place or executed. A file that does not match is deleted.
- Secrets go into the OS keychain, never into a plain-text file. The one exception is the machine key of the service on macOS and Linux, in a file only root can read (see the decisions).
- Interface text is in French, in `ui/src/lib/i18n/fr.json`, and so are the guides in `docs/guides/`. The texts of the home page (`site.*`) are also in English, in `en.json`. Everything else (code, comments, logs, errors, command-line help, tests, docs, commits) is in English.
- Every function that compares a local state with a manifest or a file list has tests. This is the heart of the product.
- Every write to a private Resolve file (preferences, library list) goes through `banc-resolve`, happens with Resolve closed, keeps a backup copy, and first checks that the format is the expected one. If the format has changed, write nothing and switch to guided mode.
- A function that depends on an unconfirmed Resolve behavior follows section 12 of the plan: check the result, have a fallback that loses nothing, and add a check to `bridge-check`.
- Measure memory and CPU at rest at the end of each phase (`cargo xtask idle-bench`) and record the result in `docs/measurements.md`.

## What cannot be tested in CI

Resolve does not exist in CI. `banc-resolve` provides a fake used by the tests. Real tests are done by hand on a machine with Resolve Studio, as listed in section 7 of `docs/ROADMAP.md`.
