# Prototype answers

The prototypes are described in section 12 of `docs/PLAN.md`. Each answer is recorded here, with the date, the Resolve version and the OS of the test.

Rule from `CLAUDE.md`: no function that depends on a Resolve behavior is coded until its prototype has an answer below. If an answer contradicts an assumption of the plan, the plan is corrected in the same commit.

The procedures are in `docs/prototypes/pN/README.md`, the shared scripts in `docs/prototypes/scripts/`.

| Prototype | Question | Status |
|---|---|---|
| P1 | Paths, Mapped Mount, Media Storage preferences | answered 2026-12-10, [below](#p1-paths) |
| P2 | Proxies without originals | answered 2026-12-10, [below](#p2-proxies-without-originals) |
| P3 | Shared library, `.resolvedbkey` key, `SetCurrentDatabase` | unanswered |
| P4 | Remote collaboration, acceptable latency | unanswered |
| P5 | Consolidation, `ReplaceClip`, locked bin, 10,000 clips | unanswered |
| P6 | Proxy generation, formats per OS | unanswered |
| P7 | Render queue tracking, `-nogui` | unanswered |
| P8 | Replacing a file held open by Resolve on Windows | unanswered |
| P9 | Silent installation of the team's plugins | unanswered |
| P10 | Stability of `iroh-blobs`, Python version, "External scripting" | unanswered |
| P11 | A project on another disk behind the Banc path (junction, nested mount, link) | unanswered |
| P12 | Placeholders like Dropbox, read by Resolve | parked, see `docs/on-demand-files.md` |

## Answer template

```
## P1. Paths

Date: 2026-11-20
Tested with: Resolve Studio 21.1, macOS 26.1 and Windows 11

Question: ...
Answer: ...
What it changes in the plan: ...
Scripts and screenshots: docs/prototypes/p1/
```

## P1. Paths

Date: 2026-12-10
Tested with: Resolve Studio 21.0.4.5 on macOS 27.3 (Apple Silicon) and Resolve Studio 21.1.0.14 on Windows 11 Pro (build 26300). The two versions differ: a `.drp` went from 21.0.4 to 21.1 and back without any message. Files moved through an SMB share. Linux was not tested.

Question 1: can the Banc volume be created as section 4 plans?

Answer: yes, on both OSes, with the commands of the plan.

- macOS: `diskutil apfs addVolume disk3 APFS Banc`, run through one administrator prompt (`osascript ... with administrator privileges`), not a terminal `sudo`. The volume mounts on `/Volumes/Banc` at once and again after a restart, before the user session. Owner `root:admin`, mode `drwxrwxr-x`, "Owners: Enabled". The editor's account (an administrator) writes to it without `sudo`. The free space is the container's. Spotlight indexes it by default. It is not shown on the desktop with the Finder's default settings.
- Windows: the registry value `B: = \??\D:\Banc` under `HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\DOS Devices`, then a restart. `B:` appears in Explorer with the label of `D:` ("Library (B:)") and its free space. A user without administrator rights creates files in `B:\`. A task run as `SYSTEM` at startup sees `B:\` (same volume serial number), so the agent's service will see it too.

Question 2: is a clip imported on one OS online on the other, without relinking by hand?

Answer: yes, in both directions, thanks to the Mapped Mount, and only thanks to it.

- Mac to PC: project `Banc-P1` created on the Mac with two clips from `/Volumes/Banc/P1/Rushes/D01/CamA`, exported as `.drp`, imported on the PC after copying the folder to `B:\P1`. The clips are online, the timeline renders the real images. The `.drp` stores `<MediaFilePath>/Volumes/Banc/P1/...</MediaFilePath>`: Resolve translates when it opens the project.
- The API returns the translated path: `GetClipProperty("File Path")` gives `B:\P1\Rushes\D01\CamA\A001.mov` on the PC (`p1/pc.json`). Consolidation (P5) therefore reads local paths.
- Without the Mapped Mount, on the same PC: `File Path` is `\Volumes\Banc\P1\...`, the clips are offline and the render fails with "Média et proxy pleine résolution introuvables" (`p1/pc-without-mapped.json`). With the Mapped Mount back and Resolve restarted, they are online again.
- PC to Mac: a third clip imported on the PC from `B:\P1\...`, added to the timeline, exported. On the Mac all three clips are online, and the API gives `/Volumes/Banc/P1/.../C001.mov` (`p1/mac-from-pc.json`). The timeline renders.
- A project keeps each path in the form of the OS that imported the clip: the `.drp` exported from the PC holds `/Volumes/Banc/...` for the two Mac clips and `B:\P1\...` for the PC clip. Banc must never assume one form when it reads a `.drp` or a database.
- Not checked: the shared database case (no PostgreSQL or Project Server between the two workstations yet), and the playback in the viewer, which the API does not show. The renders stand in for it.

Question 3: where are Media Storage and the Mapped Mount stored, and can Banc write them?

Answer: in two text files per user, which Banc can write with Resolve closed. Excerpts and details in [`prototypes/p1/preferences.md`](prototypes/p1/preferences.md).

- `config.dat` (blocks `Site.1.FS.N.*`, count in `Site.1.FS.Count`) and `.config.data` (`IoFsNum`, `IoFsMount_N`, `IoFsMappedMount_N`, numbered differently), in `~/Library/Preferences/Blackmagic Design/DaVinci Resolve/` on macOS and `%APPDATA%\Blackmagic Design\DaVinci Resolve\Preferences\` on Windows.
- Plain text, no checksum, owned by the user: no administrator rights needed. Resolve read the hand-written entries without complaint and kept them.
- Because the files are per user, the session helper writes them, not the service.
- Not answered: which of the two files carries the Mapped Mount on its own (Banc writes both), and the forms the Media Storage window accepts when typed by hand.

What it changes in the plan:

- Section 4: the preference files are named, per user, written by the session helper with Resolve closed. The APFS volume needs one administrator prompt, the `B:` letter one prompt and a restart.
- Section 11: new row for the Resolve preferences.
- P5 can rely on `File Path` being the local path. A `.drp` or database holds both forms.
- macOS, to fix in phase 3: with `root:admin` and `drwxrwxr-x`, an editor account that is not an administrator cannot write to the volume. Only an administrator account was tested. Banc must set the owner or turn ownership off (`diskutil disableOwnership`) when it creates the volume, then test with a standard account.
- To decide in phase 3: turn Spotlight indexing off on the Banc volume (`mdutil -i off`), since it reads every rush.

Scripts and results: `docs/prototypes/p1/`: `mac.json`, `pc.json`, `pc-without-mapped.json`, `pc-after-c001.json`, `mac-from-pc.json` (summaries of `inventory.py`: per clip, presence, path, online status and proxy fields), `preferences.md`.

## P2. Proxies without originals

Date: 2026-12-10
Tested with: same machines and versions as P1. Proxies made by `test_media.py` (option 3 of the procedure): three UHD ProRes 422 HQ originals and their 960x540 ProRes Proxy, same name and timecode, in `Proxy/` next to the originals.

Question: on a workstation that only has the `Proxy` folders, are clips linked to their proxies, and can you edit?

Answer: yes to both. Rendering, however, needs the originals.

- Link: Resolve linked each proxy by itself when the originals were imported, because the proxy sits in `Proxy/` with the same name. The API shows `Proxy = 960x540` and `Proxy Media Path = .../Proxy/A001.mov` (`p2/0-full.json`). `link_proxies.py` was not needed.
- Scenario A, same Mac, originals moved away: clips `Offline`, `Proxy Media Path` kept (`p2/A-no-originals.json`). Through the API: `AppendToTimeline` and a reframe (`ZoomX`) work. When the originals came back, Resolve took them again by itself.
- Scenario B, the PC with the proxies only, copied to `B:\P2\...\Proxy`: the proxies are found, at the translated path `B:\P2\Rushes\D01\CamA\Proxy\A001.mov`, though they never existed at the Mac path (`p2/B-other-workstation.json`). The Mac's reframe was kept. A clip added on the PC with a reframe, exported, opened on the Mac with the originals: the four items and their reframes apply to the originals (`p2/B-back-on-mac.json`), and the UHD render (3840x2160) is correct.
- Rendering without the originals fails on both OSes: "Média et proxy pleine résolution introuvables pour A003.mov". No render setting to use the proxies instead was found through the API.
- Not checked through the API, still to look at by hand: the badge in the Media Pool, playback in the viewer, the Color page on a proxy, the names in the Playback > Proxy Handling menu, transitions (not available in the API).

Side findings, useful for P7 and the bridge:

- The render job status is translated in the French interface (`Terminer`, `Échec`), so Banc must not compare it with `Complete` or `Failed`. Use the completion percentage and the presence of an error instead, or confirm a language-independent field in P7.
- `Project.SaveProject` does not exist in 21.x; `ProjectManager.SaveProject()` does. Resolve also saved edits made through the API after `CloseProject` without a save.
- `ImportProject(path, name)` with two arguments works and avoids a name clash.
- Python 3.12 (macOS) and 3.14 (Windows) both load `fusionscript`, with "External scripting" set to Local (`System.Scripting.Mode = 1` in `config.dat`). For P10.

What it changes in the plan:

- Sections 5 and 6 stand: a workstation edits on proxies alone, and the `Proxy` subfolder is enough for the link. `LinkProxyMedia` stays a fallback.
- Section 9: any render, local or delegated, needs the timeline's originals on the rendering machine. Banc fetches them first, and "Render" on a workstation that has only proxies starts with that fetch.

Scripts and results: `docs/prototypes/p2/`: `0-full.json`, `A-no-originals.json`, `B-other-workstation.json`, `B-back-on-mac.json`.
