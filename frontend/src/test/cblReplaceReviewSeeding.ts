/**
 * Database seeding helpers for the CBL replacement specs.
 *
 * Seeding is skipped unless a disposable test database URL is configured
 * (E2E_TEST_DB_URL or RUST_ROLL_DATABASE_URL); the specs keep their
 * pure-browser behavior elsewhere.
 */
import { execFileSync } from 'node:child_process'
import { expect } from './fixtures'

/**
 * Resolve the disposable test database for direct seed SQL.
 *
 * The slot contract exposes the e2e database URL (for example
 * `postgresql://postgres:postgres@localhost:5438/comic_pile_test`); seeding is
 * skipped when no URL is configured so the specs keep their pure-browser
 * behavior elsewhere.
 *
 * @returns The database URL, or null when seeding is disabled.
 */
function seedDatabaseUrl(): string | null {
  const raw = process.env.E2E_TEST_DB_URL ?? process.env.RUST_ROLL_DATABASE_URL
  if (raw && raw.trim().length > 0) return raw.trim()
  return null
}

/** Quote one SQL string literal safely for `psql -c` execution. */
function sqlLiteral(value: string): string {
  return `'${value.replace(/'/g, "''")}'`
}

/** Run one seed statement against the test database via psql. */
function runSeedSql(sql: string): void {
  const url = seedDatabaseUrl()
  expect(url, 'E2E_TEST_DB_URL must point at the disposable e2e database').toBeTruthy()
  if (!url) return
  execFileSync('psql', [url, '-v', 'ON_ERROR_STOP=1', '-qt', '-c', sql], {
    stdio: ['ignore', 'ignore', 'pipe'],
  })
}

/** One global CBL source row this helper seeds for one spec. */
export interface SeededSource {
  sourceListId: number
  name: string
  sourcePath: string
  contentHash: string
  revisionSha: string
  /** Source rows in `cbl_position` order; each resolves to one owned Issue. */
  entries: Array<{ position: number; seriesName: string; issueNumber: string }>
}

/** One already-created owned thread whose issue the source entries resolve to. */
export interface SeededThread {
  threadId: number
  title: string
  issueId: number
}

/**
 * Seed the shared CBL catalog rows and per-reader ComicVine identities one
 * spec needs so the REAL v2 replacement preview/commit/undo endpoints resolve
 * the source entries instead of 404ing on unseeded fake catalog ids.
 *
 * Seeding mirrors the Rust fixture in
 * `native/roll-service/tests/reading_list_replacement/support.rs`:
 * `cbl_sources`, `cbl_source_lists` and the source's ComicVine issue
 * `external_identities` are global and idempotent per `sourceListId`; the
 * owned-issue confirmation (`issue_external_identity_mappings`) is per reader
 * and idempotent per `issueId`. Both are safe to call from every spec sharing
 * one database.
 *
 * @param source - One shared catalog source with resolved source entries.
 * @param threads - Owned threads whose issues the source entries resolve to.
 * @returns Nothing; the caller drives the browser against the seeded rows.
 */
export function seedReplacementSource(
  source: SeededSource,
  threads: SeededThread[],
): void {
  const sourceId = source.sourceListId
  const repositoryId = sourceId * 10 + 1
  runSeedSql(`
    INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
    VALUES (${repositoryId}, 'shared/cbls', ${sqlLiteral(source.revisionSha)}, NOW(), NOW(), NOW())
    ON CONFLICT (id) DO NOTHING`)
  runSeedSql(`
    INSERT INTO cbl_source_lists
      (id, source_id, source_path, name, declared_issue_count, content_hash,
       revision_sha, active, created_at, updated_at)
    VALUES
      (${sourceId}, ${repositoryId}, ${sqlLiteral(source.sourcePath)},
       ${sqlLiteral(source.name)}, ${source.entries.length}, ${sqlLiteral(source.contentHash)},
       ${sqlLiteral(source.revisionSha)}, TRUE, NOW(), NOW())
    ON CONFLICT (id) DO UPDATE SET
      source_path = EXCLUDED.source_path,
      name = EXCLUDED.name,
      declared_issue_count = EXCLUDED.declared_issue_count,
      content_hash = EXCLUDED.content_hash,
      revision_sha = EXCLUDED.revision_sha,
      active = TRUE`)

  for (const entry of source.entries) {
    const identityId = sourceId * 1000 + entry.position + 1
    runSeedSql(`
      INSERT INTO external_identities
        (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
      VALUES
        (${identityId}, 'comicvine', 'issue', ${sqlLiteral(`${sourceId}-cv-${entry.position}`)},
         '{}'::json, NOW(), NOW())
      ON CONFLICT (id) DO NOTHING`)
    runSeedSql(`
      INSERT INTO cbl_source_entries
        (list_id, position, series_name, issue_number, volume_year, publication_year,
         external_issue_identity_id, external_series_identity_id, created_at)
      SELECT ${sourceId}, ${entry.position}, ${sqlLiteral(entry.seriesName)},
             ${sqlLiteral(entry.issueNumber)}, NULL, NULL, ${identityId}, NULL, NOW()
      WHERE NOT EXISTS (
        SELECT 1 FROM cbl_source_entries
        WHERE list_id = ${sourceId} AND position = ${entry.position}
      )`)
  }

  // Per-reader confirmation of each seeded issue against its ComicVine
  // identity. The reader resolves the entry through the canonical ComicVine
  // path, exactly like the Rust fixture's confirmed mapping.
  for (const thread of threads) {
    const entry = source.entries.find((item) => item.seriesName === thread.title)
    expect(entry, `seeded source must carry an entry for ${thread.title}`).toBeTruthy()
    if (!entry) continue
    const identityId = sourceId * 1000 + entry.position + 1
    runSeedSql(`
      INSERT INTO issue_external_identity_mappings
        (issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at)
      SELECT ${thread.issueId}, ${identityId}, 'confirmed', 'test', '{}'::json, NOW(), NOW()
      WHERE NOT EXISTS (
        SELECT 1 FROM issue_external_identity_mappings
        WHERE issue_id = ${thread.issueId} AND external_identity_id = ${identityId}
      )`)
  }
}
