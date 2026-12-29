# Developing Banc

## Tools

| Tool | Version | Installation |
|---|---|---|
| Rust | the one in `rust-toolchain.toml` | rustup installs it on the first `cargo` |
| cargo-nextest | 0.9.151 | `cargo install --locked cargo-nextest@0.9.151` |
| cargo-deny | 0.20.2 | `cargo install --locked cargo-deny@0.20.2` |
| Node.js | 22 or later | |
| pnpm | the one in `ui/package.json` | `corepack enable` |
| Python | 3.7 or later | |
| ruff | 0.16.9 | `pipx install ruff==0.16.9` |
| gitleaks | 8.30.1 | `go install github.com/zricethezav/gitleaks/v8@v8.30.1` |

The versions in this table are those of `.github/workflows/ci.yml`. Change both together.

To build the Linux arm64 target from an amd64 machine, you also need `gcc-aarch64-linux-gnu`.

The test of the tray icon and `idle-bench` need `dbus-daemon` and `dbus-send` on Linux (`dbus` package): they start a private bus.

The window (`ui/src-tauri`, step `app`) needs the Tauri prerequisites. On Debian or Ubuntu: `sudo apt-get install libwebkit2gtk-4.1-dev librsvg2-dev libxdo-dev`. Nothing more on macOS (Xcode command line tools) and Windows (WebView2 is part of Windows 11). On a Linux machine without them, run the other steps: `cargo xtask check fmt architecture clippy tests migrations frontend python deny secrets commits`.

## Commands

| Command | Effect |
|---|---|
| `cargo xtask check` | All CI checks, in order, stopping at the first failure |
| `cargo xtask check clippy tests` | Only the steps listed |
| `cargo xtask hooks` | Enables the repository's `commit-msg` hook |
| `cargo xtask schema` | Rewrites `migrations/schema.sql` after adding a migration |
| `cargo xtask dev-server` | Server with `dev/server.toml`, data in `.dev/`, web admin on http://localhost:8080 |
| `cargo xtask dev-agent` | Agent in the foreground, data in `.dev/agent`, endpoint `.dev/agent.sock` |
| `cargo xtask dev-ui` | Frontend in development mode, `/api` proxied to the dev server |
| `cargo xtask dev-app` | The window, connected to the development agent; needs `dev-ui` running |
| `cargo xtask bundle-app` | The window with the agent and the session helper beside it, as an installer. On Linux, the `.deb` and the `.rpm` in `dist/linux`, built in containers by `packaging/linux/build.sh` (needs Docker) |
| `packaging/linux/smoke-test.sh --build`, then with `el8`, `el9`, `fedora`, `ubuntu` or `debian` | Installs, updates and removes the Linux packages in a container with systemd, after `bundle-app` |
| `cargo xtask next-version` | The version the commits since the last tag call for |
| `cargo xtask update-e2e --build`, then `--run` as administrator | A real update of this machine through the system service |
| `cargo xtask dist` | Release binaries for the current machine in `dist/<target>/` |
| `cargo xtask dist --target <target>` | Same for another target, option can be repeated |
| `packaging/server/smoke-test.sh` | Starts the Compose setup locally and checks it, database included (ports 80 and 443 free, images built as in `pr.yml`) |
| `packaging/depot/smoke-test.sh` | Starts a server and a depot in containers and finds a published file in the depot (images `banc-server:latest` and `banc-server:depot`, built as in `pr.yml`, no fixed port) |
| `packaging/server/collaboration-test.sh` | Three workstations in one project of the shared library, with a simulated Resolve (images `banc-server:latest`, `banc-server:depot` and `banc-server:postgres`, built as in `pr.yml`, no fixed port) |
| `PLAYWRIGHT=<folder> dev/direct-video.sh <case> <browser>` | An export watched in a real browser, between simulated routers: straight from the depot, through the server, and from one to the other. Needs release builds, `ui/dist`, `ffmpeg` and Playwright, no administrator right |
| `dev/direct-links.sh` | Direct links between simulated routers: cuts, hosts with and without a firewall, three workstations in every order of start, in about two minutes. `KEEP=<folder>` keeps the logs, which `TOPOLOGY_LOG=banc_link=debug` fills. A line `STOPPED` says that the machine was too busy to run a program: its silence is not one of the network. Linux 6.12, `nft` and `iproute2`, no administrator right |
| `cargo xtask idle-bench` | Memory and CPU at rest, on Linux: agent alone, agent enrolled, session helper with its icon (needs `dbus-daemon`) |
| `cargo run --release -p banc-server --example safety_bench <new file>` | Fills a new database with 200 projects, 300,000 files and 1,000,000 locations, and times the first page of the web admin |
| `cargo xtask pr-title "<title>"` | Checks a PR title |

## The `check` steps

| Step | What it runs |
|---|---|
| `fmt` | `cargo fmt --all --check` |
| `architecture` | Refuses any OS-specific code outside `banc-platform` |
| `clippy` | `cargo clippy --workspace --all-targets --locked -- -D warnings` |
| `tests` | `cargo nextest run --workspace --locked`, then the doc tests. A test that lasts 3 minutes is ended and fails (`.config/nextest.toml`) |
| `migrations` | Applies the migrations to an empty database and compares the schema with `migrations/schema.sql` |
| `frontend` | In `ui/`: `pnpm install --frozen-lockfile`, `lint`, `check`, `test`, `build`, `build:invite` (the page of the invitations, in `ui/dist-invite`) |
| `app` | Builds `ui/`, then in `ui/src-tauri`: `cargo fmt --check`, `clippy`, `test`, `cargo deny` |
| `python` | `ruff check`, `ruff format --check`, compilation of each script in `resolve-scripts/` |
| `deny` | `cargo deny --locked check` |
| `secrets` | `gitleaks` on the branch's commits and on uncommitted changes |
| `commits` | Commit message convention for the branch |

`secrets` and `commits` compare the branch with `origin/main`. The `--base <ref>` option changes that starting point.

## Running the server locally

```bash
(cd ui && pnpm build)      # the dev server serves ui/dist
cargo xtask dev-server
cat .dev/server/setup-token
```

Open http://localhost:8080, enter the token and create the first admin. To start again from an empty server, stop it and delete `.dev/server`.

Creating invitations needs the admin key, registered from the window ("Clé d'administration").

## Running a workstation locally

```bash
cargo xtask dev-agent          # data in .dev/agent, no root needed
cargo run -p banc-agent -- status --socket .dev/agent.sock
cargo run -p banc-agent -- enroll '<banc://join link>' --socket .dev/agent.sock
```

The window: `cargo xtask dev-ui` in one terminal, `cargo xtask dev-app` in another. It talks to the development agent (`BANC_AGENT_SOCKET`). The server only accepts `http://` for `localhost`: against a remote server, use its `https://` address.

How the server works is described in `docs/server.md`, the workstation side in `docs/workstation.md`.

## Commit messages

The full rule is in section 15 of `docs/PLAN.md`. The check lives in `crates/xtask/src/commits.rs`, with its tests. It verifies:

- the `type(scope): description` format and the lists of types and scopes;
- the scope, required for `feat`, `fix`, `refactor`, `perf` and `test`;
- the description, which starts with a lowercase verb in the imperative mood and ends without a period;
- the first line, 72 characters at most;
- a `Refs: phase N` line in the body, with the prototype if there is one;
- a `BREAKING CHANGE:` line when the title carries a `!`.

The imperative check looks at the ending of the first word. It stops `added`, `adding` or `fixes`; it does not understand English.

Dependabot commits are exempt.

## Rules enforced by the tools

- `unwrap()` and `expect()` outside tests: refused by clippy, configured in `Cargo.toml` and `clippy.toml`.
- `println!`, `eprintln!`, `dbg!`, `todo!`: refused by clippy. A binary writes to its logs.
- OS `cfg` outside `banc-platform`: refused by the `architecture` step. `xtask` is a development tool; the rule does not apply to it.
- Licenses and duplicate dependencies: `deny.toml`. Adding a license to the list is decided in review.

## Adding a migration

See `migrations/README.md`.
