import { execFileSync } from 'node:child_process'

/** One CBL source entry the replacement preview should resolve. */
export interface CblSourceSeedEntry {
  seriesName: string
  issueNumber: string
  /** Owned issue the entry must resolve to through a confirmed identity. */
  issueId: number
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

function databaseUrl(): string {
  const url = process.env.RUST_ROLL_DATABASE_URL ?? process.env.DATABASE_URL
  if (!url) {
    throw new Error('RUST_ROLL_DATABASE_URL or DATABASE_URL is required to seed test data')
  }
  return url
}

function runSql(sql: string): void {
  execFileSync('psql', [databaseUrl(), '-v', 'ON_ERROR_STOP=1', '-c', sql], { stdio: 'pipe' })
}

/**
 * Seed one global CBL source list so the real v2 replacement preview/commit can
 * resolve the same entries the browser test reviews.
 *
 * CBL sources are produced by the mirror ingest, not by an HTTP route, so the
 * browser acceptance suite provisions the exact source rows it exercises. Each
 * entry gets a deterministic ComicVine issue identity that is confirmed against
 * the owned issue the test created; the canonical adoption engine then resolves
 * it exactly like an ingested source.
 *
 * @param seed - Source list id/name and the entries it should contain.
 */
export function seedCblSource(seed: CblSourceSeed): void {
  const statements = seed.entries.map((entry, position) => {
    const externalId = `e2e-${seed.id}-${position}`
    return `
      INSERT INTO external_identities
        (provider, entity_type, external_id, metadata_json, created_at, updated_at)
      VALUES ('comicvine', 'issue', ${quote(externalId)}, '{}'::json, NOW(), NOW())
      ON CONFLICT (provider, entity_type, external_id) DO UPDATE SET updated_at = NOW();
      -- One fixture identity maps to exactly one current owned issue; a mapping
      -- left by an earlier run must not make resolution ambiguous.
      DELETE FROM issue_external_identity_mappings
      WHERE external_identity_id = (
        SELECT id FROM external_identities
        WHERE provider = 'comicvine' AND entity_type = 'issue'
          AND external_id = ${quote(externalId)}
      );
      INSERT INTO issue_external_identity_mappings
        (issue_id, external_identity_id, status, evidence_source, confidence,
         created_at, updated_at, evidence_json)
      SELECT ${entry.issueId}, id, 'confirmed', 'e2e-fixture', 1.0, NOW(), NOW(), '{}'::json
      FROM external_identities
      WHERE provider = 'comicvine' AND entity_type = 'issue'
        AND external_id = ${quote(externalId)}
      ON CONFLICT (issue_id, external_identity_id) DO UPDATE
        SET status = 'confirmed', updated_at = NOW();
      INSERT INTO cbl_source_entries
        (list_id, position, series_name, issue_number, external_issue_identity_id, created_at)
      SELECT ${seed.id}, ${position}, ${quote(entry.seriesName)}, ${quote(entry.issueNumber)},
             id, NOW()
      FROM external_identities
      WHERE provider = 'comicvine' AND entity_type = 'issue'
        AND external_id = ${quote(externalId)};
    `
  }).join('\n')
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
    -- Explicit fixture ids must not be handed out again to a later default insert.
    SELECT setval(
      'cbl_source_lists_id_seq',
      GREATEST((SELECT COALESCE(MAX(id), 1) FROM cbl_source_lists), 1)
    );
    DELETE FROM cbl_source_entries WHERE list_id = ${seed.id};
    ${statements}
  `
  runSql(sql)
}

/**
 * Save one overlap choice on a Reading List, exactly as the overlap-decisions
 * API stores it, so replacement preservation and Undo restoration can be
 * asserted against the same data Roll's eligibility evaluator reads.
 *
 * @param listId - Owned Reading List that holds the choice.
 * @param continuingIssueId - Issue whose series continues.
 * @param waitingIssueId - Issue whose series waits.
 */
export function seedOverlapDecision(
  listId: number,
  continuingIssueId: number,
  waitingIssueId: number,
): void {
  runSql(`
    WITH pair AS (
      SELECT l.user_id, l.id AS list_id,
             (SELECT m.external_identity_id FROM issue_external_identity_mappings m
              WHERE m.issue_id = ${continuingIssueId} AND m.status = 'confirmed'
              ORDER BY m.id LIMIT 1) AS continuing_id,
             (SELECT m.external_identity_id FROM issue_external_identity_mappings m
              WHERE m.issue_id = ${waitingIssueId} AND m.status = 'confirmed'
              ORDER BY m.id LIMIT 1) AS waiting_id
      FROM custom_cbl_lists l
      WHERE l.id = ${listId}
    )
    INSERT INTO custom_cbl_overlap_decisions
      (user_id, list_id, continuing_external_identity_id,
       waiting_external_identity_id, created_at, updated_at)
    SELECT user_id, list_id, continuing_id, waiting_id, NOW(), NOW()
    FROM pair
    WHERE continuing_id IS NOT NULL AND waiting_id IS NOT NULL
      AND continuing_id <> waiting_id
    ON CONFLICT (list_id, continuing_external_identity_id, waiting_external_identity_id)
      DO NOTHING;
  `)
}
