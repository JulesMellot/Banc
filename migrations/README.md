# Server database migrations

A migration is a file named `NNNN_lowercase_name.sql`. Numbers follow each other from `0001`, with no gap. A migration merged into `main` is never modified again: add a new one instead.

`banc-server` embeds these files at compile time and applies the missing ones when it opens the database.

`schema.sql` keeps the schema obtained once all migrations are applied to an empty database. After adding a migration:

```bash
cargo xtask schema
```

Migrations run with the foreign keys off, and SQLite checks them before each commit. To change a `CHECK`, write the table again as `0030_camera_role.sql` does: a new table, the rows, `DROP`, then `RENAME`. Test it on `crates/banc-server/src/db_filled.sql`, which needs a row in each new table that refers to a machine.

Review the diff of `schema.sql` before committing. `cargo xtask check migrations` fails if the file no longer matches the migrations.

The target data model is described in section 3 of `docs/PLAN.md`. `0001_enrollment.sql` and `0002_public_url.sql` hold the phase 1 tables.
