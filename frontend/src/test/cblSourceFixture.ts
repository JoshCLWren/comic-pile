import { execFileSync } from 'node:child_process'

/** One CBL source entry the replacement preview should resolve. */
export interface CblSourceSeedEntry {
  seriesName: string
  issueNumber: string
}

/** A global CBL source list provisioned directly in the test database. */
export interface CblSourceSeed {
  id: number
  name: string
  entries: CblSourceSeedEntry[]
}

function quote(value: string): string {
  return `'${value.replaceAll("'", "''")}'`
}

/**
 * Seed one global CBL source list so the real v2 replacement preview/commit can
 * resolve the same entries the browser test reviews.
 *
 * CBL sources are produced by the mirror ingest, not by an HTTP route, so the
 * browser acceptance suite provisions the exact source rows it exercises. The
 * seeded entries intentionally carry no ComicVine identities: the canonical
 * title/number reconciliation resolves them to the owned issues the test
 * created.
 *
 * @param seed - Source list id/name and the entries it should contain.
 */
export function seedCblSource(seed: CblSourceSeed): void {
  const databaseUrl = process.env.RUST_ROLL_DATABASE_URL ?? process.env.DATABASE_URL
  if (!databaseUrl) {
    throw new Error('RUST_ROLL_DATABASE_URL or DATABASE_URL is required to seed CBL sources')
  }
  const entries = seed.entries
    .map(
      (entry, position) =>
        `(${seed.id}, ${position}, ${quote(entry.seriesName)}, ${quote(entry.issueNumber)}, NOW())`,
    )
    .join(', ')
  const sql = `
    INSERT INTO cbl_sources (repository, revision_sha, synced_at, created_at, updated_at)
    VALUES ('shared/cbls', 'fixture-revision', NOW(), NOW(), NOW())
    ON CONFLICT (repository) DO UPDATE
      SET revision_sha = EXCLUDED.revision_sha, synced_at = EXCLUDED.synced_at;
    INSERT INTO cbl_source_lists
      (id, source_id, source_path, name, declared_issue_count, content_hash, revision_sha,
       active, created_at, updated_at)
    SELECT ${seed.id}, id, ${quote(`fixture-${seed.id}.cbl`)}, ${quote(seed.name)},
           ${seed.entries.length}, ${quote(`fixture-hash-${seed.id}`)},
           ${quote(`fixture-revision-${seed.id}`)}, TRUE, NOW(), NOW()
    FROM cbl_sources WHERE repository = 'shared/cbls'
    ON CONFLICT (id) DO UPDATE
      SET source_id = EXCLUDED.source_id,
          content_hash = EXCLUDED.content_hash,
          revision_sha = EXCLUDED.revision_sha,
          active = TRUE,
          updated_at = NOW();
    DELETE FROM cbl_source_entries WHERE list_id = ${seed.id};
    INSERT INTO cbl_source_entries (list_id, position, series_name, issue_number, created_at)
    VALUES ${entries};
  `
  execFileSync('psql', [databaseUrl, '-v', 'ON_ERROR_STOP=1', '-c', sql], { stdio: 'pipe' })
}
