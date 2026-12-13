# comicpile-migrate

Native Rust migration runner backed by [refinery](https://crates.io/crates/refinery). Alembic is retired; new schema changes are append-only SQL under `migrations/`.

```sh
MIGRATE_DATABASE_URL=postgresql://... cargo run --locked -p comicpile-migrate -- up
MIGRATE_DATABASE_URL=postgresql://... cargo run --locked -p comicpile-migrate -- plan
```

The runner reads `MIGRATE_DATABASE_URL`, falling back to `DATABASE_URL`, and strips supported SQLAlchemy `+asyncpg`/`+psycopg` URL prefixes. `plan` exits 0 when no migrations are pending and 10 when work remains; other failures exit non-zero with a sanitized message.

## Migration history

- `V1__baseline.sql` reproduces the former Alembic baseline schema.
- `V2__queue_exclusion_groups.sql` is the last schema change covered by the Alembic adoption stamp.
- `V3` and later migrations are Rust-only and always execute on an adopted Alembic database.
- Never edit an applied migration, and never rename one that has landed anywhere.

## Naming new migrations

New migrations are **unversioned**: `U<unix-seconds>__description.sql`, for
example `U1790000000__roll_tag_filters.sql` (`date +%s` prints the number).
Refinery's `U` prefix is the mechanism that makes this safe: a numbered
`V<n>` migration below a database's highest applied version is refused, but
an unversioned migration applies whenever it lands, in number order among
the pending set. The number only has to be *unique* — epoch seconds make
collisions between independent branches practically impossible, and nobody
pre-allocates "the next version", so parallel migration PRs no longer
collide or need renumbering. Rules:

- Generate the number when you create the file (`date +%s`); never reuse a
  number already in `migrations/` (check with `ls migrations/`; the
  companion factory diagnostics in Rotisserie #516 adds a
  `baste migrations` view once it lands). Two migrations in one PR get two
  increasing numbers.
- If a migration depends on objects from another *unlanded* migration, its
  number must be later than that migration's, so fresh databases apply the
  dependency first. Independent additive migrations (the common case) need
  no ordering care at all.
- `V1`..`V24` stay sequential versioned history. Do not add new `V<n>`
  files: a branch minted before main advanced would be refused on databases
  that already applied a higher number.
- Epoch seconds fit the runner's current `i32` version type until 2038;
  revisit (refinery's `int8-versions` feature) before then.

The runner adopts supported Alembic-managed databases by recording V1/V2 as already applied without executing them, guarded by `alembic_version`. The historical heads `c44050000002` and `i5378deferred01` adopt V1 and run V2; `m54i537800001` adopts both. Any other revision, or a non-empty schema without `alembic_version`, is refused. An empty database is initialized by running all migrations and stamping the historical Alembic head. A session advisory lock serializes concurrent migration runs.

## Schema fixture drift guard

`native/roll-service/tests/fixtures/schema/public_schema.sql` is a normalized
`pg_dump --schema-only` of the `public` schema produced by applying all embedded
migrations to an empty database. `native/migrate/tests/runner.rs` compares the
migrated schema against this fixture and fails on drift (tables, columns, types,
defaults, constraints, indexes, functions, triggers; owner/grants/ordering and
`refinery_schema_history`/`alembic_version` are ignored).

Supported `pg_dump` clients: CI and the committed fixture use the PostgreSQL 16
client from the `postgres:16` service image. Newer clients are also supported:
pg_dump 18+ emits named `NOT NULL` constraints inline as
`col type CONSTRAINT name NOT NULL`, and the normalizer rewrites them to the
plain `col type NOT NULL` form before comparison, so a PG18 client produces the
same normalized fixture as PG16. Do not hand-edit the fixture with version-specific
constraint names.

Regenerate the fixture after adding a migration:

```sh
MIGRATE_TEST_DATABASE_URL=postgresql://postgres:postgres@127.0.0.1:5437/postgres \
  UPDATE_SCHEMA_FIXTURE=1 \
  cargo test -p comicpile-migrate --test runner schema_fixture_matches_migrations -- --nocapture
```

If two migration branches both regenerate the fixture, resolve the conflict
by re-running the command above on the merged tree — never by hand-editing
the dump. The merged output is deterministic, so the re-run either matches
one side or produces the union cleanly.

CI applies the committed Rust migrations to disposable PostgreSQL databases. There is no Alembic parity build, `make roll-test-schema` target, or Python migration runtime.

See `docs/DATABASE_SAVE_LOAD.md` for backup/restore and `docs/DEPLOYMENT.md` for the production plan-then-conditional-up workflow.
