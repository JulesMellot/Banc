# Python scripts for the Resolve bridge

These scripts are embedded in `banc-session` and run by it alone, when it needs to talk to DaVinci Resolve. [`docs/resolve-bridge.md`](../docs/resolve-bridge.md) describes the bridge. The rules:

- A script reads its request as one line of JSON on standard input, since a list of clips can be longer than a Windows command line. It writes a single JSON object to standard output: `{"ok": ...}`, or `{"error": {"kind": ..., "detail": ...}}` for the errors Banc understands.
- Never compare a text that Resolve translates.
- Standard library only, plus the `DaVinciResolveScript` module provided by Resolve.
- The syntax stays compatible with the oldest Python version Resolve accepts. That is Python 3.7 (`ruff.toml`), since workstations may have any Python 3.

Checks (`cargo xtask check python`): `ruff check`, `ruff format --check`, then compilation of each script.

| File | Role |
|---|---|
| `bridge.py` | The commands of the bridge, and the functions the others share |
| `rushes.py` | The import of the rushes and their proxies |
| `notes.py` | The good takes and the notes of the team on their clips |
| `media.py` | All the media of a project, and the comparison of a file with a clip |
| `bridge_check.py` | The self-test, `banc-session bridge-check` |
| `simulated/Modules/DaVinciResolveScript.py` | Stands in for Resolve's module in the tests of `banc-resolve`. Not embedded. |
| `diagnostic.py` | Workstation diagnostics, run by hand |

`diagnostic.py` prints the Python version running it and says whether Resolve's scripting module loads. It serves workstation diagnostics.
