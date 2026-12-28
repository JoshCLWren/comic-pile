# CBL catalog load and manual refresh

The catalog is data, not structure. **Never add a migration that loads it.**

One earlier migration, `U1797252303__seed_cbl_catalog.sql`, did the initial
load (1,714 CBL files, 338,585 entries, from
[JoshCLWren/CBL-ReadingLists](https://github.com/JoshCLWren/CBL-ReadingLists)
at commit `310f3a19d8347fc29a936c38fb1531200b1554b4`). It has been applied, so
it stays unedited. The test database leaves it out.

For a subsequent fork change, fetch the public mirror and use its full commit
SHA. The generator reads the committed Git blobs directly (not a dirty working
tree), reuses the Rust CBL parser, accounts for every tracked CBL file, and fails
before loading anything if any file cannot be parsed.

Apply it manually through the existing trusted operations runner (not a direct
agent production connection):

    scripts/sync_cbl_catalog.sh --apply /path/to/CBL-ReadingLists <full-sha>

The manual command requires CBL_INGEST_DATABASE_URL or MIGRATE_DATABASE_URL
and psql. It applies all changes in one transaction, with no personal reader
writes. The canonical repository alias is reconciled in place, and exact
external identities, list IDs, and unchanged occurrence IDs are retained.
Removed lists become inactive without deleting their provenance. The SQL
checks persisted file and occurrence totals, source hashes, and exact
occurrence contents before it commits. Same-revision replays do not rewrite
unchanged rows. If both legacy and canonical repository rows already exist,
the reconcile fails safely rather than guessing which source IDs to merge.

The existing offline cbl_ingest tool remains available for its inventory and
read-only dry-run reports. No production secrets are used by the generator.
