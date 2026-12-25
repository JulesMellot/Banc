# What Resolve really does

Results of `banc-session bridge-check` on real machines, per system and Resolve version. How to run it: [`resolve-bridge.md`](resolve-bridge.md#the-self-test). A result that contradicts section 12 of [`PLAN.md`](PLAN.md) corrects it.

What P1 and P2 saw by hand is in [`prototypes.md`](prototypes.md).

| Run | Machine | Library |
|---|---|---|
| Mac, 2026-12-25 | Resolve Studio 21.0.4.5, macOS 27.4 | local |
| PC, 2026-12-25 | Resolve Studio 21.1.0.14, Windows 11, Banc 0.19.0 | the team's, PostgreSQL through the tunnel |

Both versions of Resolve see the same shared library.

On the Mac, everything after `render_queue` ran during a render that the self-test had not waited for, so it says nothing: "again" below. On the PC, no job was added (see [below](#adding-a-job)), so what needs a rendered file was not tried. The self-test was corrected after these runs.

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
- **Not tried**: opening, closing or deleting a project, and starting a second job. A dialog could then wait for a person. Banc does none of them.

What Banc does with it: [the bridge](resolve-bridge.md#while-resolve-renders).

## Adding a job

On the PC, `AddRenderJob` gave an empty text at once 2 times out of 19, though the mode, the format and the settings were accepted: once right after `DeleteRenderJob`, once right after a timeline was made and shown. In the second case, the same call one second later gave a job. The refused calls left no job in the queue. A call that works takes 0.1 to 0.35 s. The page, the codec and the kind of slashes make no difference.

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
| `render` | A job in individual clips reaches 100%, and the file stops growing | works | differs: job not added | to do |
| `render_queue` | The queue answers during a render, and says afterwards: 100%, the timeline and the file of a render in one file. Recorded: how long the answers take (`seconds_during`), the fields of a job, whether the duration is given | again | not tried | to do |
| `during_render` | The table [above](#during-a-render), as "before > during > after" for each call, with `GetMediaStorage`, `GetCurrentFolder`, `GetRenderPresetList` and `AddRenderJob`. No name nor path | new | new | to do |
| `proxy_link` | A proxy in `Proxy/` is linked by the import, `LinkProxyMedia` links any other. `kept_by_replace_clip`, only recorded: whether the clip keeps its proxy when its file is replaced | again | not tried | to do |
| `asset_bins` | Sounds and images come into bins that follow their folders, once, and the person stays in their bin | again | works | to do |
| `media_storage` | Resolve lists a folder of the disk, groups an image sequence in one entry, and adds entries to a bin. Recorded: whether `ImportMedia` with a pattern makes one clip of the sequence | again | differs: 3 | to do |
| `proxy_command` | A proxy made by Banc's own commands: only our job runs, the jobs, settings and target folder of before are back, the file has the duration, frame rate and timecode of the original, and the link is read back | again | not tried | to do |
| `existing_media` | The Media Pool lists every clip with its file and proxy. Resolve gives the length, frame rate, start and size of a file imported to be compared, and still gives those of a clip whose file is gone. Nothing of the comparison stays | to do | to do | to do |
| `drp_version` | An exported `.drp` is a zip whose `project.xml` carries the version of Resolve in `DbAppVer`. Otherwise Banc leaves the refusal of a later version to Resolve | again | works | to do |
| `current_database` | Type and address of the current library. Run it once on a shared library too: without an address, Banc would take it for a local one | again | works | to do |
| `select_library` | The current library is found in Resolve's list, described the same way, can be selected, and nothing to keep is open afterwards (`nothing_to_keep_after`). Run it on a shared library too: `address_form` says how Resolve writes the address | again | differs: 4 | to do |
| `settings_with_a_timeline` | What Resolve answers when the frame rate is changed once a timeline exists. Banc never does it | works: refused | works | to do |
| `project_name` | A renamed project keeps its identifier and is listed under its new name, and a second project with that name is refused | again | works | to do |
| `open_project` | A project closed then opened by its name keeps its identifier, and what Resolve shows in between counts as no open project | again | works | to do |
| `versions` | A project is exported open then closed. Recorded, whether two exports of the same state hold the same files: open then closed (`same_content_twice`), closed twice (`same_content_closed`), closed again after an opening (`same_content_reopened`), and which files differ. Brought back under a new name, it is a new project (`new_id`), with its timelines and media paths, and Resolve does not open it by itself | again | differs: 5 | to do |

`settings_with_a_timeline` on the Mac: the frame rate was refused, as expected. `collaboration_setting` on both: 158 settings listed, none mentions collaboration. `timeline_sources` on the Mac: the compound clip was named, not opened. `drp_version` on the PC: 21.1.0.0014, in a `.drp` with `Gallery.xml` and `project.xml`.

1. **`project_settings`**: only `videoCaptureLocation` was refused, on both. Banc no longer writes it. What someone records elsewhere is moved into the project like any other file.
2. **`replace_open_file`**: on the Mac, the file was replaced and read again, but an item of the timeline moved. The new file is one second longer, and the next run says what moved. On the PC, Windows kept the file open and it was not replaced, as section 12 of the plan expects. Banc relies on neither: it never gives a clip the path that it has already.
3. **`media_storage`** on the PC: three numbered PNG files were listed one by one, and not added as one entry. [An image sequence](ingest.md#the-import) may come in as separate stills. Not solved.
4. **`select_library`** on the PC: a project was open afterwards. Banc does not count on the contrary: it reads the library again, and looks at what is open before it leaves it.
5. **`versions`** on the PC: only `same_content_twice` was false, between an export of the open project and one of the closed project. What it means for Banc is in [the versions](projects.md#nothing-changed).

Not tried by the self-test yet: starting Resolve to open a project, two people creating the same project at the same time, two people with different cache folders in one project, exporting a project that a colleague has open, the proxies of a restored version, a bin locked by someone else, starting Resolve for a render, moving from a local library to a shared one, connecting Resolve to an empty library, the latency of collaboration.

For each run, replace "to do", "again" or "new" with the status and note below the date, the Resolve version, the Python version and the facts of what differs.
