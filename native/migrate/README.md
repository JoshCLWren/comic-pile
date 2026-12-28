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
  number already in `migrations/` (check with `ls migrations/`). Two
  migrations in one PR get two increasing numbers.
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

## Structure here, data moves in scripts

A migration changes structure and runs on every database, forever. Do not add
a test for one: the migration job passes or fails, and the tests of code that
uses the changed tables cover the rest.

A one-off data move is not a migration. Run it once against production as a
script, then delete the script. Add the new structure in one migration, run the
script, and remove the old structure in a later one. Never edit a migration
that has already been applied.

## Schema determinism check

There is no committed schema fixture — the expectation is derived at test
time. `native/migrate/tests/runner.rs` applies all embedded migrations to a
scratch database, dumps it with `pg_dump --schema-only`, restores the dump
into a fresh database and dumps again, repeating until the normalized dump
is a fixed point — restoring it once more reproduces it exactly (the first
restore canonicalizes a few PostgreSQL deparse forms) — and asserts that
fixed point is reached (tables, columns, types, defaults, constraints,
indexes, functions, triggers; owner/grants/ordering and
`refinery_schema_history`/`alembic_version` are ignored). Both dumps come
from the same `pg_dump` binary in the same run, so client version skew
cannot flake the comparison; the normalizer still canonicalizes version
differences such as pg_dump 18's named `NOT NULL` constraints
(`col type CONSTRAINT name NOT NULL` → `col type NOT NULL`).

The committed golden dump this replaced forced every migration PR to
regenerate one large generated file and conflict with every other
migration PR, so the owner chose the derived check instead, accepting the
loss of a reviewed golden diff. The replacement guarantee is broader than
dump determinism: `native/migrate/tests/schema_parity.rs` proves a fresh
install and an incremental upgrade from an earlier production state
(through `V21`, seeded with representative rows) converge on the identical
normalized schema, asserts the objects the recent migrations are intended to
create (`V22`–`V24`) explicitly, and asserts the seeded rows survive the
upgrade semantically — so a migration that only works on one path, or silently
does nothing, fails. New migrations are included automatically. There is
nothing to regenerate.

CI applies the committed Rust migrations to disposable PostgreSQL databases. There is no Alembic parity build, `make roll-test-schema` target, or Python migration runtime.

See `docs/DATABASE_SAVE_LOAD.md` for backup/restore and `docs/DEPLOYMENT.md` for the production plan-then-conditional-up workflow.
