# Peer files and the depot

The agent can publish and fetch individual files. An agent enrolled with the **depot** machine role automatically follows the team catalog. This works independently of Resolve.

## Using it

Upgrade the [server and agents](diagnostics.md#rollout). Enroll the participating agents with invitations for the same team. Choose the depot machine role when creating its invitation. Each agent needs a live server connection. Check it with `banc-agent status`.

On the source workstation run the following as the editor.

```sh
banc-agent publish "/path/to/clip.mov"
```

The command prints the 64 lowercase hex digits of the BLAKE3 hash after the server acknowledges the announcement. Copy that value to the receiving workstation and choose a new destination name in an existing directory.

```sh
banc-agent fetch <hash> "/path/to/new-clip.mov"
```

Replace `<hash>` with the printed value. Both commands accept `--socket <path>` for a non-default agent endpoint. A destination that already exists is left intact. The destination filesystem must support hard links.

**Access is team-wide.** Only publish material intended for the whole team. Any active enrolled machine that knows the hash can request the file. Local users with access to the agent socket can publish and fetch as that machine. There are no per-project permissions yet. [Projects](projects.md) use the same transfers and add paths and revisions. Revocation prevents further network access. It cannot erase copies already received.

## Storage and recovery

- The CLI opens paths as the current user. The system service receives only a hash, size and verified bytes. It stores a private copy under its state directory in `identities/<machine-key>/store`. A new enrollment gets a separate store.
- Allow space for a full copy on every participating agent, plus each user file, temporary data and verification metadata. There is no automatic eviction, disk quota or unpublish command. Each file is limited to 16 TiB. The depot needs room for the whole catalog.
- The VPS stores content hashes, sizes and reported locations. A source must be online and must check the requesting machine and hash with the VPS before sending. Direct addresses are kept for the session. The agent tries direct connections first, then the team's relay if configured. The VPS has no media cache in this version.
- Transfer uses `banc/blobs/1` and verified 16 KiB groups. Checkpoints keep verified ranges on the agent so a retry can continue from another source. Rerun a failed command with the same hash or unchanged source. User-facing output appears only after verification. A source detecting corruption invalidates its record and attempts to withdraw its announcement.
- The depot checks missing hashes on connection and on catalog notices, and retries unfinished work after five minutes. It skips workstation package installation. Use [Diagnostics](diagnostics.md) to check transfers and reported copies. A successful publish confirms a catalog entry. It does **not** confirm another copy. Counts include offline machines and can become stale. Keep the originals and a separate backup.

Resolve integration, project permissions, concurrent ranges from several peers, cache management and a packaged NAS image remain future work.
