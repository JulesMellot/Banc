# On-demand files and choice of disk

**Status, 2026-12-22**: only the choice of disk for the whole volume was kept. It is done (lot 3.4), see [projects](projects.md#choice-of-the-disk). One project on another disk and the placeholders are dropped, with their prototypes P11 and P12.

Idea recorded on 2026-12-10. The question: could Banc work like Dropbox or Google Drive, with files that look present but take no space until they are read, an OS-level "free up space", and a choice of the disk that holds the files, without changing the `/Volumes/Banc` / `B:\` path?

These are two separate ideas. The second fits the plan now. The first is parked.

## 1. Choice of disk: fits the plan

Goal: people do not fill their system disk. The path seen by Resolve never changes.

### Whole volume on a chosen disk (phase 3)

Section 4 of the plan already allows it:

- macOS: the APFS volume is added to the container of the chosen disk.
- Windows: `B:` points to `<disk>:\Banc`.
- Linux: the mount point or the link points to the chosen folder.

What to add in phase 3: when the volume is created, the window lists the disks with their free space. The default is the internal disk with the most free space. The admin can set a minimum free space in the manifest.

### One project on another disk (after P11)

`/Volumes/Banc/<project>` becomes a link to `<other disk>/Banc/<project>`. Resolve keeps seeing the same path.

| OS | Mechanism | Rights |
|---|---|---|
| Windows | directory junction (`mklink /J`), transparent to applications | none |
| macOS | a second APFS volume on the other disk, mounted at `/Volumes/Banc/<project>` through `/etc/fstab` (UUID and mount point); a symbolic link as a fallback | administrator, once per disk |
| Linux | bind mount or symbolic link | administrator for a bind mount |

Rules:

- **Unplugged disk.** The project shows "disk X not connected". Banc never treats missing files as deleted and publishes nothing about them.
- **Moving a project between disks.** Copy, check the hashes, swap the link, all with Resolve closed. Then free the old copy.
- **No change to the store.** Its records are keyed by the path under the volume, so they stay valid.

To check first (prototype P11):

- **Resolved paths.** Does Resolve record `/Volumes/Banc/...` or the resolved real path when it imports through a link? A resolved path would break the other workstations.
- **Mapped Mount.** Does the Mapped Mount still translate below a mount point or a junction?
- **Speed.** Is reading through the link any slower?

## 2. Placeholders like Dropbox: parked

### How it would work

| OS | API | Notes |
|---|---|---|
| macOS | File Provider (`NSFileProviderReplicatedExtension`, macOS 12+), an app extension inside `Banc.app` | Apple's supported route, used by Dropbox, OneDrive and Google Drive. Not a kernel extension and not FUSE. Needs the Developer ID certificate and an App Group (phase 7). Rust bindings: `objc2-file-provider`. |
| Windows | Cloud Files API (`CfRegisterSyncRoot`, `CfCreatePlaceholders`, `FETCH_DATA` callback) | The sync root can be `D:\Banc`, behind `B:`. Registered per user. The callbacks are answered by a process in the user's session. Rust: `windows` crate, or the `cloud-filter` crate. |
| Linux | none without FUSE | Files stay real files. |

Banc would declare every published file of an open project as a placeholder. The callback asks the agent for the data, and the agent fetches it over `banc/blobs/1`. "Free up space" and "Always keep on this device" would then come from Finder and Explorer.

### Why not now

1. **Path.** On macOS a File Provider folder lives under `~/Library/CloudStorage/<provider>`, per user, not at `/Volumes/Banc`. It would need a link from `/Volumes/Banc`, with the same question as P11 about the path Resolve records.
2. **Originals that look online.** P2 showed that Resolve edits on proxies when the originals are offline, and that is cheap and predictable. A placeholder original looks online. Resolve would then read it for thumbnails, waveforms, scopes, the Color page and renders, which means downloads of several GB that nobody asked for, and a frozen interface while they run. Limiting placeholders to proxies and media removes the risk, but also most of the gain: those files are small and fetched automatically anyway.
3. **One more manual step.** On recent macOS the user has to enable the extension in System Settings. That breaks the "install, paste, done" principle, so it has to be flagged before any code.
4. **The "no virtual disk with a driver" principle.** Banc would not ship a driver (on Windows, `cldflt.sys` is the OS's own filter), but the principle would need to be revised openly, not bent.
5. **Cost.** A process in the session must answer the callbacks while placeholders exist, within the session helper's 10 MB. And there are two very different APIs to maintain, with Linux left out.

### What the plan already gives without placeholders

Section 5 of the plan already provides:

- originals on demand;
- proxies and media fetched automatically;
- "Free up space" for files the depot has confirmed;
- files hashed in place, with no second copy in a store;
- an APFS volume that shares its container's space.

A cheap addition for phase 3 covers most of the "do not fill my disk" need: in the window, for each project, the space used on this workstation against the total, and "free up space" per project and per class.

### If it comes back

Run prototype P12 first. Put a placeholder original (File Provider on macOS, Cloud Files on Windows) in a project, then watch what Resolve reads. Does it hydrate the file when it shows a thumbnail? When it opens the project? When it plays with "Prefer proxies"? A hydration of a few GB that nobody asked for at project opening ends the idea.
