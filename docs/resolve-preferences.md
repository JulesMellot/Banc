# Resolve's preferences

Banc sets two things in the preferences of DaVinci Resolve, so that a clip imported on one workstation is online on the others:

- the Banc volume in Media Storage, with its path on the other system as Mapped Mount (`/Volumes/Banc` and `B:\`);
- external scripting on "Local" (`System.Scripting.Mode = 1`), which [the bridge](resolve-bridge.md) needs.

The code is in `banc_resolve::preferences`. The files and their format come from prototype P1: [`prototypes/p1/preferences.md`](prototypes/p1/preferences.md). Their shape was counted again on a Mac and a PC with Resolve 21.1 (2026-12-25).

## Who, and when

These files belong to a person, so `banc-session` writes them, as the user. The service never does. It checks:

- once after the session helper starts, as soon as the agent says that the machine is a workstation of a team;
- when the window opens, after each synchronization started there, and when the user comes back to a window that shows a message. The window runs `banc-session preferences`, which prints one line of JSON.

There is no timer. If something must be written while Resolve is open, one process of the user sleeps until Resolve ends (kqueue on macOS, a process handle on Windows), then checks again. When the files are already right, nothing waits.

Nothing is read or written while the disk of the Banc volume is unplugged, nor before the volume exists, which is at the first synchronization, or when joining the [shared library](workstation.md#joining-the-library).

## What is written

`config.dat` gets a new entry after the last one, shaped like the first real folder of the list, and its count. `.config.data` has its own list and its own numbers. An entry that already points to the Banc volume is repaired in place. Every other line stays as it is, byte for byte.

Not every line is a setting. On the Mac and on the PC, `config.dat` ends with a network path alone, `//server/share`, with no key. What it is for is not known. Banc keeps such lines where they are, reads nothing in them, and does not count on their number or their form. It never adds a setting between another setting and a line like that, which may belong to it, and nothing after the list that ends the file.

`System.Scripting.Mode` goes from `0` to `1`, and is added if it is missing. `2` (network) stays: someone chose it, and it should include local scripts. This has not been checked in Resolve.

The order of a write:

1. Read both files and work out both new contents. If one is refused, neither is written.
2. Nothing to change: stop.
3. Resolve open: wait.
4. Take the lock, read again, copy both files and read the copies back.
5. Check once more that Resolve is closed and that the files have not moved.
6. Write each file next to the old one, with the same permissions, then rename. If the second fails, the first is put back.

On the Mac, `.config.data` may belong to root. Banc replaces it by a rename, which the folder allows, not the file: the new one belongs to the user, with the same permissions.

The copies are in `resolve-preferences/<time in ms>/`, in the user's Banc folder: `~/Library/Application Support/Banc` or `%LOCALAPPDATA%\Banc`. They are never deleted. To go back, close Resolve and put both files back in place. Banc sets them again at the next check.

## When Banc writes nothing

| `reason` | Cause |
|---|---|
| `unsupported` | Linux: nobody has checked where these files are |
| `unknown_format` | a line that names one of the settings of Banc without being `key = value`, a line that is not a setting right where Banc must add one, a mark at the start of the file, a Windows line ending, a count that does not match, a gap in the numbers, a repeated key, an unknown field, only one of the two files, a symbolic link |
| `conflict` | another location is already mapped to the Banc volume. Resolve accepts one only. |
| `read_only` | the file is read-only |
| `no_backup` | the copy could not be made |
| `io` | reading or writing failed |

The window then shows the settings to make by hand, once. "C'est fait" keeps the answer in `resolve-preferences-confirmed`, in the same Banc folder. Another reason asks again, and Banc sets the files by itself as soon as it can read them. The exact cause is in the log of the session helper. The team journal only gets the category.

The window also has a short message when Resolve must be closed, or opened a first time. It shows nothing otherwise.

## Trying it by hand

On a Mac and on a PC, with a project already synchronized once on both:

1. Copy Resolve's two files somewhere, for comparison.
2. Remove the Banc entry in Preferences > System > Media Storage if there is one, set external scripting to None, and leave Resolve open.
3. Open Banc. The window asks to close Resolve.
4. Close Resolve, wait five seconds, come back to the window: the message is gone.
5. Compare the files with the copies. Only the lines of the Banc volume, the two counts and the scripting mode differ. The previous versions are in Banc's `resolve-preferences` folder.
6. Open Resolve. Media Storage shows the Banc volume and its Mapped Mount, scripting is on Local, the other locations have not moved.
7. Close and open Resolve again, then Banc: no message, no new copy.
8. Import a clip from the Banc volume on the Mac, export the project as `.drp`, synchronize, import it on the PC. The clip is online. Do it the other way round.

On Linux, the window shows the settings once, until "C'est fait".
