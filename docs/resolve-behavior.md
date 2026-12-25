# What Resolve really does

Results of `banc-session bridge-check` on real machines, per system and Resolve version. How to run it: [`resolve-bridge.md`](resolve-bridge.md#the-self-test). A result that contradicts section 12 of [`PLAN.md`](PLAN.md) corrects it.

**No run yet.** The checks have only run against a simulated scripting module, which proves nothing about Resolve. What P1 and P2 saw by hand is in [`prototypes.md`](prototypes.md).

| Check | What it tells | macOS | Windows | Linux |
|---|---|---|---|---|
| `project_id` | A project keeps its identifier when it is saved | to do | to do | to do |
| `project_settings` | Each setting of `banc_resolve::settings::Key` exists under that name and reads back the value written, in an empty project | to do | to do | to do |
| `color_settings` | Every color space, tone mapping and ACES output that a template can give reads back as written | to do | to do | to do |
| `foreign_folder` | A stills folder of another system stays as it was written | to do | to do | to do |
| `collaboration_setting` | Recorded only: the names of the settings that mention collaboration, since none is documented | to do | to do | to do |
| `new_clips` | Clips are found by identifier, with their path | to do | to do | to do |
| `timeline_items` | The items of a timeline lead to their clips and paths | to do | to do | to do |
| `replace_clip` | `ReplaceClip` leaves the timeline as it was, both ways | to do | to do | to do |
| `replace_command` | The command of consolidation, on a clip used in two timelines, with a color and a marker: everything stays, both ways | to do | to do | to do |
| `replace_open_file` | A file used by the open project can be replaced, and `ReplaceClip` with the same path reads it again | to do | to do | to do |
| `timeline_sources` | The files of a timeline are found, those of a timeline nested in it too. `compound_opened`: whether those of a compound clip are. Banc expects not, and names the clip | to do | to do | to do |
| `proxy_format` | DNxHR LB in `.mov` can be selected | to do | to do | to do |
| `render` | A job in individual clips reaches 100%, and the file stops growing | to do | to do | to do |
| `render_queue` | The queue answers during a render, and says afterwards: 100%, the timeline and the file of a render in one file. Recorded: how long the answers take (`seconds_during`), the fields of a job, whether the duration is given | to do | to do | to do |
| `proxy_link` | A proxy in `Proxy/` is linked by the import, `LinkProxyMedia` links any other. `kept_by_replace_clip`, only recorded: whether the clip keeps its proxy when its file is replaced | to do | to do | to do |
| `asset_bins` | Sounds and images come into bins that follow their folders, once, and the person stays in their bin | to do | to do | to do |
| `media_storage` | Resolve lists a folder of the disk, groups an image sequence in one entry, and adds entries to a bin | to do | to do | to do |
| `proxy_command` | A proxy made by Banc's own commands: only our job runs, the jobs, settings and target folder of before are back, the file has the duration, frame rate and timecode of the original, and the link is read back | to do | to do | to do |
| `existing_media` | The Media Pool lists every clip with its file and proxy. Resolve gives the length, frame rate, start and size of a file imported to be compared, and still gives those of a clip whose file is gone. Nothing of the comparison stays | to do | to do | to do |
| `drp_version` | An exported `.drp` is a zip whose `project.xml` carries the version of Resolve in `DbAppVer`. Otherwise Banc leaves the refusal of a later version to Resolve | to do | to do | to do |
| `current_database` | Type and address of the current library. Run it once on a shared library too: without an address, Banc would take it for a local one | to do | to do | to do |
| `select_library` | The current library is found in Resolve's list, described the same way, can be selected, and no project counts as open afterwards. Run it on a shared library too: `address_form` says how Resolve writes the address | to do | to do | to do |
| `settings_with_a_timeline` | What Resolve answers when the frame rate is changed once a timeline exists. Banc never does it | to do | to do | to do |
| `project_name` | A renamed project keeps its identifier and is listed under its new name, and a second project with that name is refused | to do | to do | to do |
| `open_project` | A project closed then opened by its name keeps its identifier, and what Resolve shows in between counts as no open project | to do | to do | to do |
| `versions` | A project is exported open then closed. `same_content_twice`: two exports of the same state hold the same files. Brought back under a new name, it is a new project (`new_id`), with its timelines and media paths, and Resolve does not open it by itself | to do | to do | to do |

Not tried by the self-test yet: starting Resolve to open a project, two people creating the same project at the same time, two people with different cache folders in one project, exporting a project that a colleague has open, the proxies of a restored version, a bin locked by someone else, starting Resolve for a render, moving from a local library to a shared one, connecting Resolve to an empty library, the latency of collaboration.

For each run, replace "to do" with the status and note below the date, the Resolve version, the Python version and the facts of what differs.
