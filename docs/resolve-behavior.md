# What Resolve really does

Results of `banc-session bridge-check` on real machines, per system and Resolve version. How to run it: [`resolve-bridge.md`](resolve-bridge.md#the-self-test). A result that contradicts section 12 of [`PLAN.md`](PLAN.md) corrects it.

**No run yet.** The checks have only run against a simulated scripting module, which proves nothing about Resolve. What P1 and P2 saw by hand is in [`prototypes.md`](prototypes.md).

| Check | What it tells | macOS | Windows | Linux |
|---|---|---|---|---|
| `project_id` | A project keeps its identifier when it is saved | to do | to do | to do |
| `new_clips` | Clips are found by identifier, with their path | to do | to do | to do |
| `timeline_items` | The items of a timeline lead to their clips and paths | to do | to do | to do |
| `replace_clip` | `ReplaceClip` leaves the timeline as it was, both ways | to do | to do | to do |
| `replace_open_file` | A file used by the open project can be replaced, and `ReplaceClip` with the same path reads it again | to do | to do | to do |
| `proxy_format` | DNxHR LB in `.mov` can be selected | to do | to do | to do |
| `render` | A job in individual clips reaches 100%, and the file stops growing | to do | to do | to do |
| `proxy_link` | A proxy in `Proxy/` is linked by the import, `LinkProxyMedia` links any other | to do | to do | to do |
| `current_database` | Type and address of the current library. Run it once on a shared library too: without an address, Banc would take it for a local one | to do | to do | to do |
| `select_library` | The current library is found in Resolve's list, described the same way, can be selected, and no project counts as open afterwards. Run it on a shared library too: `address_form` says how Resolve writes the address | to do | to do | to do |

Not tried by the self-test yet: a bin locked by someone else, starting Resolve for a render, moving from a local library to a shared one, connecting Resolve to an empty library, the latency of collaboration.

For each run, replace "to do" with the status and note below the date, the Resolve version, the Python version and the facts of what differs.
