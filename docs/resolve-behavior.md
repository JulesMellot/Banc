# What Resolve really does

Results of `banc-session bridge-check` on real machines, per system and Resolve version. How to run it: [`resolve-bridge.md`](resolve-bridge.md#the-self-test). A result that contradicts section 12 of [`PLAN.md`](PLAN.md) corrects it.

What P1 and P2 saw by hand is in [`prototypes.md`](prototypes.md).

| Run | Machine | Library |
|---|---|---|
| Mac, 2026-12-25 | Resolve Studio 21.0.4.5, macOS 27.4 | local |
| PC, 2026-12-25 | Resolve Studio 21.1.0.14, Windows 11, Banc 0.19.0 | the team's, PostgreSQL through the tunnel |
| Mac, 2026-12-25, twice | Resolve Studio 21.0.4.5, macOS 27.4, Banc 0.20.1 | the team's, 81 ms away |
| PC, 2026-12-25 | Resolve Studio 21.1.0.14, Windows 11, Banc 0.20.1 | the team's, 23 ms away |

Both versions of Resolve see the same shared library.

In the first two runs: on the Mac, everything after `render_queue` ran during a render that the self-test had not waited for, so it says nothing: "again" below. On the PC, no job was added (see [below](#adding-a-job)), so what needs a rendered file was not tried. The self-test was corrected after them. With 0.20.1, the PC went to the end, and the Mac stopped at `proxy_command` both times ([a save that fails](#a-save-that-fails)).

## During a render

Measured with a script that made the same calls before, during and after a render.

| Call | Before | During | After the end, or `StopRendering` |
|---|---|---|---|
| `GetProductName`, `GetVersionString`, `GetProjectManager` | ok | ok | ok |
| `GetCurrentDatabase` | value | **nothing**, also from a new connection | value |
| `GetDatabaseList` (PC only) | value | **nothing** | value |
| `SaveProject` | true | **nothing** | true |
| `GetCurrentPage` | value | **nothing** | value |
| `ImportMedia` (Mac only) | clips | **refused** | clips |
| `GetCurrentProject`, its `GetName` and `GetUniqueId` | ok | ok | ok |
| `IsRenderingInProgress`, `GetRenderJobList`, `GetRenderJobStatus` | ok | ok | ok |
| `GetCurrentTimeline`, `GetTimelineCount`, `GetSetting`, the Media Pool and its root folder, `GetProjectListInCurrentFolder` | ok | ok | ok |

The PC only tried the library, `SaveProject`, `GetCurrentPage` and `GetCurrentProject`: the same as the Mac, on 21.1 and in a shared library.

- **The end.** After a render that ends by itself, everything answers at once (0.06 s).
- **A stop.** `StopRendering` gives nothing, true or false. `IsRenderingInProgress` stays true for 0.3 to 0.8 s, and everything answers as soon as it is false.
- **The status** is translated: "Prêt", "Exportation", "Terminer", "Annulé" on the Mac, "Complete" on the PC. `TimeTakenToRenderInMs` may be missing.
- With 0.20.1, `during_render` found the same on both, with `AddRenderJob` as "value > nothing > value", and an end 0.8 s after a stop.
- **Not tried**: opening, closing or deleting a project, and starting a second job. A dialog could then wait for a person. Banc does none of them.

What Banc does with it: [the bridge](resolve-bridge.md#while-resolve-renders).

## Dialogs

While a dialog waits for a person, a script gets nothing more from Resolve. Either the call that opened it never returns, or `GetCurrentDatabase` and `GetCurrentPage` give nothing while `IsRenderingInProgress` is false.

| Call | What was seen |
|---|---|
| `CreateTimelineFromClips` with a name that the project has already | a dialog, and the call never returns |
| `LoadProject` of a project open on another machine without collaboration | the dialog "Projet en cours" (cancel, or open for reading only), and the call never returns. Stopped after 60 s |
| `SaveProject` on the blank `Untitled Project` | the library stayed hidden for 163 s, until Resolve saved a project under a name that only a person can have given: a dialog that asks for a name. Deduced from the log, the dialog itself was not seen |
| A save that fails | [see below](#a-save-that-fails) |
| `SetName` and `CreateProject` with a name that is taken (PC) | no dialog: refused at once |

`CreateTimelineFromClips` gives nothing, at once and without a dialog, for a name with `/` or `:`. `-` is accepted.

Not measured: what stays in Resolve when the script is stopped while its call waits for the answer. Banc takes the dialog as still open, and does nothing more.

What Banc does with it: [the bridge](resolve-bridge.md#while-a-dialog-waits).

## No connection at all

`scriptapp` gives nothing in more cases than "External scripting" turned off:

- Resolve starts. It answered after 31 s on the Mac, with the blank project open.
- Only the project manager is on the screen, and no project is open (Mac): still nothing 2 minutes after the start, without a message anywhere.
- The Mac went to sleep with Resolve open.

## A save that fails

On the Mac only, twice out of two runs, in `proxy_command`. Resolve showed "Erreur au cours de l'enregistrement du projet" (open again without the changes, or export them first), and its log has a `duplicate key value violates unique constraint "SyRecordInfo_pkey"`, then the same for `"SmTimelineFilter_pkey"`. Its logs since January have no other. The PC did the same in the same library without an error.

In the second run, in seconds from the first save of the temporary project:

| At | What Resolve's log says |
|---|---|
| 0 to 4 | saves of about 600 ms, several of them postponed because a transaction was going on |
| 3.3 to 4.5 | the timeline of the proxy is shown, and set up three times |
| 5.3 to 7.1 | about 30 changes of page |
| 8.9 and 9 | the two errors |
| 9 to 9.5 | the render, of one frame |
| 13 | the render is over, and the library stays hidden to the end |
| 16.5 | Resolve's window loses the focus: probably the dialog |

So the error comes before the render or as it starts, not from what is cleaned after it.

**The cause is not known.** A guess: Resolve saves the new timeline twice at once, by its live save and as a render starts, over a slow link. A fault of 21.0.4 that 21.1 does not have, or two versions of Resolve on one library, explain it as well. Banc now [saves before it starts a render](resolve-bridge.md#starting-a-render), which only helps if the guess is right. `library_lost` in the next report tells.

## Resolve that ended

On the PC, Resolve ended twice on 2026-12-25. Once normally, by its log. Once about 15 s after a person closed the dialog of a timeline name that was taken: no line of an end in its log, no crash in the journal of Windows, no dump. A person may have closed it. Nothing was lost.

## Adding a job

On the PC, `AddRenderJob` gave an empty text at once 2 times out of 19, though the mode, the format and the settings were accepted: once right after `DeleteRenderJob`, once right after a timeline was made and shown. In the second case, the same call one second later gave a job. The refused calls left no job in the queue. A call that works takes 0.1 to 0.35 s. The page, the codec and the kind of slashes make no difference.

With 0.20.1, one try every 0.5 s, the job came at the try number:

| Machine | Tries |
|---|---|
| Mac | 1, 6, 6, 3, 2 |
| PC | 2, 3, 3, 3 |

Measured again on the PC, one try every 0.25 s:

| When | Seconds until the job |
|---|---|
| right after `SetCurrentTimeline` and `SetRenderSettings` | 0.14, 1.02, 0.53, 0.53 |
| after a pause of 3 s | 0.28, 0.28 (first try) |
| after `OpenPage("deliver")`, which was the page already | 0.53, 0.53 |

Resolve seems to need a moment after its settings changed, and a longer one on the Mac: about 2.5 s at most. [What Banc does](resolve-bridge.md#adding-a-job).

## Image sequences

On both systems, `MediaStorage` lists numbered PNG files one by one, and `AddItemListToMediaPool` makes a still of each. `ImportMedia([{"FilePath": ".../shot.%04d.png", "StartIndex": 1, "EndIndex": 3}])` makes one clip, whose path names the whole sequence. [What Banc does](ingest.md#image-sequences).

## Several people in one project

Seen on 2026-12-25 with the Mac (21.0.4) and the PC (21.1), in one project of the team's library, through the tunnel. The project opened on both, then the Mac's Resolve closed it. Its log:

```
Failed connecting to collaborator [name] on IP 10.0.8.4 port 50059
Unable to establish network connections to all collaboration clients, close project
```

**Measured**

- Each Resolve listens on `0.0.0.0:50059` once a project in collaboration is open, and stops when it closes.
- It looks for the others at the address from which PostgreSQL sees them. `10.0.8.4` was the container of the Banc server, the same for everyone; before a redeployment it was `10.0.8.3`, and so was the address in the log.
- A colleague that cannot be reached closes the project.
- On Windows, a program can listen on `127.0.0.2:50059` next to a Resolve on `0.0.0.0:50059`, and gets what is sent to that address.

Seen again on 2026-12-25 with Banc 0.21.0, which [connects the Resolves](workstation.md#between-the-resolves-of-a-project), on one network. The project stays open on both. The PC's log:

```
Sent handshake message to collaborator [name] on IP 127.77.0.3 port 50067
Collaboration network layer established
```

and the Mac's:

```
Collaboration handshake: Sent handshake error message to [name] on IP 127.77.0.2 and version 21.1.16, required version is 21.0.16.
Active collaborators updated 127.0.0.1,<identifier of the Mac>
```

**Measured, the second time**

- A Resolve learns the port of a colleague. The PC went straight to 50067, where the Mac's Resolve was, and not to 50059.
- A Resolve that finds its port taken by Banc takes the next free one, on macOS: the agent held 50059 to 50066 of the Mac's own address, and Resolve took 50067. These are the ports of the second Mac or Linux workstation of a team, which follows from the order of enrollment.
- One TCP connection, from the last one in the project to the first. The first never connected to the other. No UDP.
- **Two versions open the same project, but do not collaborate.** The Mac (21.0.4) refused the handshake of the PC (21.1): it compares 21.0.16 with 21.1.16. The closing dialog does not come, and the PC logs no error. What follows is half a collaboration: the Mac shows a colleague without a name ("127.0.0.1 joined the project"), the chat goes from the PC to the Mac only, and a change of a timeline shows once it is closed and opened again.
- The Mac names its colleague 127.0.0.1, the address the connection came from, and not the one in the database.

Banc therefore says it when two versions are in the library, and connects to a Resolve from the address of the colleague.

**Seen by the user with one version on both** (Mac and PC on 21.2.0, Banc 0.21.1 on 2026-12-25, then 0.22.0 on 2026-12-26)

- The chat goes both ways, and the changes of the other arrive, color grading included. The refused handshake of the two versions, or the address of the connection, explained the chat in one direction: both were corrected between the two tests, so which one did it is not known.
- It also works with the Mac on the connection of a phone, away from the network of the PC.
- Through the relay, a change of a timeline took very long to show, or showed once the person changed page and came back. The next day, with a [direct link to the server](workstation.md#direct-or-relayed) (27 to 34 ms, both machines on one home network) and the same Resolve, the user calls it "ultra fast". As far as this comparison shows, the delay came from the relayed path to the shared library. Neither was measured in seconds.

**Said by Blackmagic's staff on their forum**: the ports go from 50059 to 50314, and Resolve takes the next one when one is busy.

**Assumed, not measured**

- Two Resolves with the same first two numbers accept each other. The log compares 21.0.16 for 21.0.4, and 21.1.16 for 21.1: the third number of the version is not in it, but no two of them were tried. Banc says nothing for 21.1.0 and 21.1.1.
- A Resolve that finds its port taken by Banc takes the next one on Linux too.
- A colleague whose address accepts, then cuts the connection at once, is taken for someone who left. If Resolve closes the project instead, the entry that a crashed Resolve leaves in the database is enough to keep the others out, until it is gone.
- Nothing else goes from one Resolve to another once both have accepted the handshake, on UDP for example.

**The systems, without Resolve**

- Linux: a port listened on at one local address cannot be taken on all of them, whatever the options and the order.
- macOS 26.7, on a GitHub machine with two users, 2026-12-25: a program of the administrator listens on 50059 to 50066 of one `127.77` address. A program of another user that then wants all the addresses gets 50067, on IPv4 or IPv6, with or without `SO_REUSEADDR` and `SO_REUSEPORT`. When the first one stops, it gets 50059 again.
- macOS, Linux and Windows let a program connect to 127.0.0.1 from a `127.77` address, once macOS has that address. The other side sees it. Tested on Linux and on a GitHub Mac by the tests of `banc_tunnel::peer`, which also run on Windows in CI.

What Banc does with it: [the workstation](workstation.md#between-the-resolves-of-a-project). `packaging/server/collaboration-test.sh` plays it with a simulated Resolve that keeps to the measured part, and closes its project like the real one when the database gives everyone the same address.

## The checks

`works` and `differs` are the statuses of the report. "not tried": it needed a rendered file.

| Check | What it tells | macOS | Windows | Linux |
|---|---|---|---|---|
| `project_id` | A project keeps its identifier when it is saved | works | works | to do |
| `project_settings` | Each setting of `banc_resolve::settings::Key` exists under that name and reads back the value written, in an empty project | differs: 1 | differs: 1 | to do |
| `color_settings` | Every color space, tone mapping and ACES output that a template can give reads back as written | works | works | to do |
| `foreign_folder` | A stills folder of another system stays as it was written | works | works | to do |
| `collaboration_setting` | Recorded only: the names of the settings that mention collaboration, since none is documented | works | works | to do |
| `new_clips` | Clips are found by identifier, with their path | works | works | to do |
| `timeline_items` | The items of a timeline lead to their clips and paths | works | works | to do |
| `replace_clip` | `ReplaceClip` leaves the timeline as it was, both ways | works | works | to do |
| `replace_command` | The command of consolidation, on a clip used in two timelines, with a color and a marker: everything stays, both ways | works | works | to do |
| `replace_open_file` | A file used by the open project can be replaced, and `ReplaceClip` with the same path reads it again. Recorded: what moves in the timeline (`moved`) | differs: 2 | differs: 2 | to do |
| `timeline_sources` | The files of a timeline are found, those of a timeline nested in it too. `compound_opened`: whether those of a compound clip are. Banc expects not, and names the clip | works | works | to do |
| `proxy_format` | DNxHR LB in `.mov` can be selected | works | works | to do |
| `render` | A job in individual clips reaches 100%, and the file stops growing | works | works | to do |
| `render_queue` | The queue answers during a render, and says afterwards: 100%, the timeline and the file of a render in one file. Recorded: how long the answers take (`seconds_during`), the fields of a job, whether the duration is given | again | works | to do |
| `during_render` | The table [above](#during-a-render), as "before > during > after" for each call, with `GetMediaStorage`, `GetCurrentFolder`, `GetRenderPresetList` and `AddRenderJob`. No name nor path | works | works | to do |
| `proxy_link` | A proxy in `Proxy/` is linked by the import, `LinkProxyMedia` links any other. `kept_by_replace_clip`, only recorded: whether the clip keeps its proxy when its file is replaced | again | works | to do |
| `asset_bins` | Sounds and images come into bins that follow their folders, once, and the person stays in their bin | again | works | to do |
| `import_beside` | Files that come in by themselves leave the bin and the selected clip of the person as they were (`GetSelectedClips`, `SetSelectedClip`). Recorded: the time per file | to do | to do | to do |
| `clip_metadata` | [What the camera wrote](cameras.md#in-resolve) goes in the empty fields of a clip, a field typed by a person stays, and nothing else of the clip changes. Recorded: the names that Resolve refuses, those that it does not give back, and those that it writes another way | to do | to do | to do |
| `review` | A drawing and a marker of [a review](resolve-bridge.md#comments-of-a-review): a track is added and named, a still goes to a frame with a length, a marker keeps its text and custom data, the track turns off, and everything goes away. Recorded: the length asked and the one received (`asked`, `got`) | to do | to do | to do |
| `media_storage` | The images of a sequence, which Resolve lists one by one, are grouped by Banc and come in as one clip that is found again. Resolve lists nothing but media | again | again | to do |
| `proxy_command` | A proxy made by Banc's own commands: only our job runs, the jobs, settings and target folder of before are back, the file has the duration, frame rate and timecode of the original, and the link is read back | failed: 6 | works | to do |
| `existing_media` | The Media Pool lists every clip with its file and proxy. Resolve gives the length, frame rate, start and size of a file imported to be compared, and still gives those of a clip whose file is gone. Nothing of the comparison stays | again | works | to do |
| `clip_notes` | [The good takes and the notes](ingest.md#good-takes-and-notes): the green flag and `Comments` go on a clip and off again, and nothing else of it changes. Recorded: what `Good Take` gives back once `1` was written there | to do | to do | to do |
| `link_originals` | A clip on its proxy, used in a timeline, gets an original of another size. Recorded: whether `LinkFullResolutionMedia` exists (`has_the_function`), what it does alone (`alone`: its answer, the path, the proxy, the name, the start, the timelines), whether Banc's command links and comes back (`command`, `command_back`), the same by `ReplaceClip` (`by_replacing`), and whether a zoom and a color can be read (`zoom_given`, `color_given`) | to do | to do | to do |
| `drp_version` | An exported `.drp` is a zip whose `project.xml` carries the version of Resolve in `DbAppVer`. Otherwise Banc leaves the refusal of a later version to Resolve | again | works | to do |
| `current_database` | Type and address of the current library. Run it once on a shared library too: without an address, Banc would take it for a local one | again | works | to do |
| `select_library` | The current library is found in Resolve's list, described the same way, can be selected, and nothing to keep is open afterwards (`nothing_to_keep_after`). Run it on a shared library too: `address_form` says how Resolve writes the address | again | works | to do |
| `settings_with_a_timeline` | What Resolve answers when the frame rate is changed once a timeline exists. Banc never does it | works: refused | works | to do |
| `project_name` | A renamed project keeps its identifier and is listed under its new name, and a second project with that name is refused | again | works | to do |
| `open_project` | A project closed then opened by its name keeps its identifier, and what Resolve shows in between counts as no open project | again | works | to do |
| `versions` | A project is exported open then closed. Recorded, whether two exports of the same state hold the same files: open then closed (`same_content_twice`), closed twice (`same_content_closed`), closed again after an opening (`same_content_reopened`), and which files differ. Brought back under a new name, it is a new project (`new_id`), with its timelines and media paths, and Resolve does not open it by itself | again | works | to do |

`settings_with_a_timeline` on the Mac: the frame rate was refused, as expected. `collaboration_setting` on both: 158 settings listed, none mentions collaboration. `timeline_sources` on the Mac: the compound clip was named, not opened. `drp_version` on the PC: 21.1.0.0014, in a `.drp` with `Gallery.xml` and `project.xml`.

1. **`project_settings`**: only `videoCaptureLocation` was refused, on both. Banc no longer writes it. What someone records elsewhere is moved into the project like any other file.
2. **`replace_open_file`**: on the Mac, the file was replaced and read again, but an item of the timeline moved. The new file is one second longer. With 0.20.1, only `source_end` moved. On the PC, Windows kept the file open and it was not replaced, as section 12 of the plan expects. Banc relies on neither: it never gives a clip the path that it has already.
3. **`media_storage`** on the PC: three numbered PNG files were listed one by one, and not added as one entry. The same on both with 0.20.1. Banc now [groups them itself](#image-sequences), and the check tries that.
4. **`select_library`** on the PC, in the first run: a project was open afterwards. Banc does not count on the contrary: it reads the library again, and looks at what is open before it leaves it.
5. **`versions`** on the PC, in the first run: only `same_content_twice` was false, between an export of the open project and one of the closed project. What it means for Banc is in [the versions](projects.md#nothing-changed).

6. **`proxy_command`** on the Mac: [a save that fails](#a-save-that-fails).

`render_command` differed on the PC, because the check gave its timeline a name with `/`. The check is corrected.

Not tried by the self-test yet: starting Resolve to open a project, two people creating the same project at the same time, two people with different cache folders in one project, exporting a project that a colleague has open, the proxies of a restored version, a bin locked by someone else, starting Resolve for a render, moving from a local library to a shared one, connecting Resolve to an empty library, the latency of collaboration.

For each run, replace "to do", "again" or "new" with the status and note below the date, the Resolve version, the Python version and the facts of what differs.
