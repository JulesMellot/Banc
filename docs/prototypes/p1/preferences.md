# P1. Media Storage preferences, excerpts

Written by hand with Resolve closed, on 2026-12-10, after a backup copy of each file. Resolve read both files at the next start, showed the Banc volume as mounted and did not rewrite the lines. Only the lines Banc adds or changes are shown. The other entries of the list stay as they are.

## Files

| OS | Folder | Files |
|---|---|---|
| macOS | `~/Library/Preferences/Blackmagic Design/DaVinci Resolve/` | `config.dat`, `.config.data` |
| Windows | `%APPDATA%\Blackmagic Design\DaVinci Resolve\Preferences\` | `config.dat`, `.config.data` |

Both files are per user, owned by the user and writable without administrator rights. Plain ASCII text, one `key = value` per line, LF line endings on both OSes. No checksum, no version line, no signature.

Counted again on 2026-12-25 with 21.1: `config.dat` ends with a path alone, on both systems. See [the preferences](../../resolve-preferences.md#what-is-written).

## `config.dat`

One block per Media Storage entry. The entries are numbered from 1 and `Site.1.FS.Count` holds their number. The existing entries were two on each workstation (macOS: `~/Movies` and `/Volumes`; Windows: a cache folder on `E:\` and `ResolveVirtual`), so the Banc volume became entry 3.

macOS:

```
Site.1.FS.Count = 3
Site.1.FS.3.Type = IOFileSys
Site.1.FS.3.Root = /Volumes/Banc
Site.1.FS.3.MappedRoot = B:\
Site.1.FS.3.MacDIO = 1
Site.1.FS.3.BrightClip = 0
```

Windows (the direct I/O key is `DIO`, not `MacDIO`):

```
Site.1.FS.Count = 3
Site.1.FS.3.Type = IOFileSys
Site.1.FS.3.Root = B:\
Site.1.FS.3.MappedRoot = /Volumes/Banc
Site.1.FS.3.DIO = 1
Site.1.FS.3.BrightClip = 0
```

The other keys of the new block are copied from entry 1, in the same order.

## `.config.data`

A second list of the mounted volumes, without the virtual entries, so its numbering differs from `config.dat`: the Banc volume became entry 2 on both workstations.

macOS:

```
IoFsNum = 2
IoFsMount_2 = /Volumes/Banc
IoFsMappedMount_2 = B:\
```

Windows:

```
IoFsNum = 2
IoFsMount_2 = B:\
IoFsMappedMount_2 = /Volumes/Banc
IoFsDirectIO_2 = 1
```

## Not answered

- Which of the two files Resolve actually reads the Mapped Mount from. Both were written, and both were emptied for the test without the Mapped Mount. Banc writes both.
- The forms the Media Storage window accepts when typed by hand (`B:`, `B:\`, `B:/`, trailing `/`). The test went through the files, not the window.
