# Continuous integration

## The workflows

| File | Trigger | Content |
|---|---|---|
| `pr.yml` | every PR and every update | `ci.yml`, the tests on Windows, and, when their files change, the window on Linux and the server, PostgreSQL and depot images. This is what a merge waits for |
| `ci.yml` | called by `pr.yml` and `release.yml` | The `cargo xtask check` steps, on Linux, in five parallel jobs |
| `full.yml` | called by `release.yml`, by a PR labelled `full-ci`, or by hand | `platforms.yml`, the idle measurement, a real update on each OS |
| `platforms.yml` | called by `full.yml` and `nightly.yml` | Clippy and tests on macOS and Windows, the window on three OSes, the five targets |
| `window.yml` | called by `pr.yml` and `platforms.yml` | The Tauri window, on the OSes asked for |
| `pr-title.yml` | PR opened, updated or retitled | Title convention |
| `nightly.yml` | every night at 2:17 UTC | `platforms.yml` with Linux, the day's advisories, caches of closed PRs dropped, issue opened on failure |
| `bundles.yml` | called by `release.yml`, by hand, or by a PR that changes the bundles | Installers and update files for macOS (two architectures), Windows and Linux; then the Linux packages installed, updated and removed on five systems. A release waits for all of it |
| `server-image.yml` | every push to `main`, version tags, by hand | The server, PostgreSQL and depot images for amd64 and arm64, tested on each, then published as tags of one ghcr package |
| `invite-page.yml` | called by `release.yml` once the version is published, or by hand on `main` | [The page that an invitation links to](server.md#the-page-of-an-invitation), built with the installers of that release and deployed on GitHub Pages |
| `release.yml` | every push to `main` | Computes the version from the commit titles, runs `ci.yml`, `full.yml` and `bundles.yml`, signs `update.json`, publishes the GitHub release |

The jobs call `cargo xtask check <step>`. A check is changed in `crates/xtask`, not in the YAML.

### Fast on the PR, complete before the release

A PR used to wait 16 to 23 minutes, mostly for macOS runners. It now waits only for what runs on machines GitHub has plenty of:

- `cargo xtask check cross-clippy` lints the macOS and Windows code **from Linux**. Clippy never links, so `crates/xtask/stub-cc.sh` stands in for the C compilers of those OSes. A compilation error on macOS is seen on the PR; a test that only fails there is not.
- `full.yml` runs after the merge. `release.yml` publishes nothing unless it passes, so a defect it finds never reaches a workstation. It does leave `main` broken until it is fixed.
- **The full CI is only for releases.** A PR runs the fast checks, whatever it touches. The `full-ci` label still runs `full.yml` on a PR, and `PR ready` then waits for it: only when a person asks.

A branch without a PR gets no CI run: `cargo xtask check` covers it, and the PR runs everything.

### Caches

GitHub keeps 10 GB of caches per repository and evicts the oldest ones beyond that, which once made PRs rebuild 580 crates. Hence: caches are named (`cache-key` of `.github/actions/rust`) and shared between workflows, the five release targets have none, debug information is off, and the nightly run drops those of closed PRs. A PR reads the caches of `main` and saves its own only when `Cargo.lock` changes. Jobs sharing a cache must set the same `CARGO_*` variables, which are part of its key.

The title has its own file because otherwise a corrected title would rerun the other checks.

## Releases

A squash-merged PR gives `main` one commit, named after the PR title. `feat` publishes a minor version, `fix`, `perf` and `refactor` a patch; `docs`, `ci`, `test`, `build` and `chore` publish nothing. The first version is `0.1.0`.

The page of the invitations follows each release. Its installers are the files that the release really has: a missing one stops the workflow, and the page of the version before stays. With GitHub Pages off, the workflow says so and ends well. If the deployment failed, run `invite-page.yml` again by hand: it takes the latest release.

The release key signs what workstations install. Its private half is the `BANC_RELEASE_KEY` secret of the repository, with a copy to keep in a password manager: if it is lost, every workstation has to be reinstalled by hand with a new public key.

## GitHub settings to apply once

These settings live in GitHub, not in the repository. No tool from this phase can apply them for you.

1. **Protection of `main`.** In Settings, Rules, Rulesets, choose "Import a ruleset" and give it `.github/rulesets/main.json`. The file forbids direct pushes, force pushes and deletion. It requires a PR up to date with `main`, squash-merged, with the `PR ready` and `PR title` checks green. If an older version of the ruleset is already imported (with the `PR prête` and `Titre de la PR` checks), edit it or import this one again: otherwise no PR can be merged, because those checks no longer exist.
2. **Squash merge.** In Settings, General, Pull Requests, keep only "Allow squash merging" and choose "Pull request title" as the default message.
3. **Dependabot.** In Settings, Advanced Security, enable "Dependabot alerts" and "Dependabot version updates".
4. **GitHub Pages.** In Settings, Pages, choose "GitHub Actions" as the source. The `github-pages` environment only accepts deployments from `main`.

On a private repository, GitHub only enforces rulesets from the Pro or Team plan upwards. With a free account, the protection imports but blocks nothing. Check by trying a direct push to `main` after the import.

GitHub only lists a check among the required checks after its first run. Open a PR before checking that both names in the ruleset are recognized.

## Phase 0 acceptance criteria

| Criterion | Where it is checked |
|---|---|
| The three binaries build for every target | "Build" job of `platforms.yml`, five targets |
| A PR with a formatting error, a clippy warning, a broken test or a badly named commit is refused | `ci.yml` fails, so `PR ready` fails |
| Pushing directly to `main` is impossible | Imported ruleset, to be tested by hand |

## What remains to be wired up

The plan asks for these checks, but they have nothing to test before the product exists.

- **End-to-end tests** in containers. `packaging/depot/smoke-test.sh` starts a server, a depot and two other agents: enrollment, a published file found in the depot, then fetched from it alone, and a replaced container. It takes about 15 seconds once the images exist. `pr.yml` runs it only when a file of the images changes, and `server-image.yml` before every publication. `packaging/server/restore-test.sh`, run in the same places, loses a server and rebuilds it from the depot's backup alone, shared library included. `packaging/server/collaboration-test.sh`, there too, opens one project on three workstations with a simulated Resolve, directly and through the relay, in less than a minute. The other scenarios of the plan (manifest, `media` revision, tunnel) run in-process with `cargo nextest`: `crates/banc-server/tests/enrollment.rs` (server, iroh, relay) and `crates/banc-agent/tests/agent.rs` (a real server and a real agent: enrollment through the local endpoint, connection, restart, revocation).
- **Idle measurement on macOS and Windows.** `idle-bench` reads `/proc`, so it only measures Linux: by hand on the others (`docs/phase1-checklist.md`).
- **Long tests** in `nightly.yml`, in phase 3.
- **Signed and notarized installers** for macOS and Windows (lot 7.2).

## Cost

macOS and Windows minutes are billed at a higher rate than Linux minutes on a private repository. Check current pricing. If the bill goes up, the first lever is to move the Windows tests from `pr.yml` to `full.yml`.

macOS arm64 runners are sometimes short: a job can wait in the queue, then be cancelled with "The job was not acquired by Runner of type hosted even after multiple attempts". That is GitHub's capacity, not the code: rerun the failed jobs (`gh run rerun <run> --failed`).
