# Team diagnostics

## Send one report

1. Sign in to the web admin and open **Réglages**, then **Journal**. The first page refreshes every five seconds. Expand an event to see its fields.
2. Reproduce the problem. After a network outage, let the agent reconnect and check that its latest events have arrived.
3. Choose **Tout afficher** to clear any filters, then **Tout télécharger en JSON**. Share `banc-diagnostics.json` privately with the person investigating, along with the approximate time, time zone and what you expected.
4. To narrow a report, select a machine, component or exact level and use **Télécharger la sélection**. The download includes every matching retained event, even when viewing an older page. Filtering by machine also narrows the machine snapshot. Team storage totals always cover the whole catalog.

The web view uses machine names from the admin's existing machine list. The report uses numeric machine IDs. Review the report before sharing. Timings, versions, sizes and correlated activity can still identify a workstation or a project.

### Export over SSH

If the web interface or proxy is down, run this from the directory of the root Compose project on the VPS. The shell saves the file on the host.

```sh
umask 077
docker compose exec -T banc banc-server --config /run/banc/banc-server.toml --diagnostics > banc-diagnostics.json
```

With the standalone Caddy installation, run this in the directory containing its Compose file.

```sh
umask 077
docker compose exec -T banc-server banc-server --config /run/banc/banc-server.toml --diagnostics > banc-diagnostics.json
```

Both commands need a running container. For a native installation, `banc-server --config /path/to/banc-server.toml --diagnostics` works even with the service stopped. The command reads the existing SQLite database in one read-only transaction. It opens no listener and runs no migrations. Its `online` values are null because only the live server knows which sessions are connected. Keep the database, raw logs, configuration, invite links, keys and tokens on the VPS.

## Rollout

Back up the server data volume as usual. Upgrade the server and its bundled admin first, using an image built from this revision or a release containing it. Keep the existing data volume. On startup the server migrates SQLite automatically. Then upgrade the agents, window and session helper. No extra listener, external log service or change to `BANC_LOG_LEVEL` is needed.

An upgraded agent negotiates extra streams on its authenticated `banc/control/1` connection. An older server omits the capability, so diagnostics stay queued locally and peer services stay offline. Older agents still appear in the inventory, with only server-side observations available. Collection starts with the new programs. There is no import of historical log files.

## Reading the JSON

- Official images include `server_revision`, the Git commit of the binary producing the report. Events from earlier deployments may predate this revision.
- `format` is 1. `generated_at` and `received_at` are Unix seconds on the VPS. Newest receipts come first. `at_ms` is the producer's Unix time in milliseconds and can differ after an outage or clock drift.
- `machine_id`, `component`, `build`, `run` and `seq` locate an event in a process. Server events may refer to a machine. The server supplies the ID for all incoming batches from the authenticated connection.
- `code` and optional `fault` describe the operation and failure category. `line` locates the Rust call site. For `interface_error`, `number` and `item` are the JavaScript line and column when available. `unhandled_rejection` carries no exception details. The web admin reports with its admin session through the server. The desktop window reports through the local agent.
- For transfers, compare the same `item` across upload, download and publication. A short 32-bit tag can collide. Only the full content hash verifies a file. `bytes`, `elapsed_ms` and `relayed` are present when known.
- `machines` includes roles, OS families, numeric versions, last contact, revocation, manifest and package states. `storage` counts unique published files, bytes and reported copies. See [peer files](peer-files.md) for what those counts mean.

## Backups and damaged files

On the server, `backup_made` then `backup_stored` (with the depot) every night. `backup_failed`, `backup_refused` and `backup_lost` are errors, and `backup_restored` marks the first start of a rebuilt server. On the depot, `files_checked` sums up a round of the [monthly check](peer-files.md#monthly-check-of-the-depot), `file_damaged` is an error and `file_repaired` its end. None of them names a file or a project: the page "Sauvegardes" of the web admin does.

## Notifications

`notification_failed` on a workstation: the system took no notification. `webhook_failed` on the server: a message was not delivered, with the kind of failure and never the address. `webhook_changed`: an admin changed the setting.

## Coverage and limits

Banc captures its own structured events from debug through error independently of the rotating text logs. A fixed schema excludes free-form messages, stack traces, hostnames, file paths, file content, addresses, full file hashes, credentials and personal names. OS logs, third-party library output, Resolve's own logs and reverse proxy logs are outside this journal.

The window, session helper and updater use a bounded channel and retry briefly when the local agent is unavailable. The agent keeps up to 512 pending events per enrollment in its private state directory and retries batches of up to 32. The VPS acknowledges after commit and deduplicates replayed batches. Its journal has a 14-day receipt window, capped at 2,000 events per producing machine or server and 10,000 overall. Writes prune old rows. The audit trail is separate.

A nonzero `dropped` reports known buffer loss. A full disk, an abrupt exit, a prolonged helper disconnect, a failure before logging starts or a machine that never connects can leave gaps. JavaScript error reporting is limited to one event per five seconds per page. Check local service logs privately when a process cannot report.
