import { execFileSync } from 'node:child_process'

/**
 * Seed helper for the shared "global CBL source" tables the v2 replacement
 * endpoints read server-side.
 *
 * The specs mock the browser-facing catalog (`/api/v2/cblSources*`) and the v1
 * adoption-preview, but `POST /api/v2/reading-lists/{listId}/replacements:preview`
 * resolves its `source_list_id` from `public.cbl_source_lists` on the server —
 * a 404 hides the review panel. These fixtures give that endpoint a real,
 * deterministic row to read: a source, its list row, and entries whose
 * series/issue pairs match the threads created by each test (the server
 * reconciles them via the title/number fallback against the owned library).
 *
 * Seeding is idempotent: the list row and entries are replaced on every call.
 * Requires a reachable Postgres; point `E2E_DATABASE_URL` (or
 * `RUST_ROLL_DATABASE_URL`) at the disposable e2e database. Defaults to the
 * docker-compose test database on 127.0.0.1:5437.
 */

export type CblSourceSeedEntry = {
  /** Series title exactly matching the created thread title. */
  seriesName: string
  issueNumber: string
}

const databaseUrl = () =>
  process.env.E2E_DATABASE_URL ??
  process.env.RUST_ROLL_DATABASE_URL ??
  'postgresql://postgres:postgres@127.0.0.1:5437/comic_pile_test'

function escapeLiteral(value: string): string {
  return value.replaceAll("'", "''")
}

export function seedCblReplacementSource(input: {
  /** The list id the mocked catalog advertises; also used as the source id. */
  listId: number
  name: string
  sourcePath?: string
  contentHash: string
  revisionSha: string
  entries: readonly CblSourceSeedEntry[]
}): void {
  const { listId, name, contentHash, revisionSha, entries } = input
  if (!Number.isInteger(listId) || listId <= 0) {
    throw new Error(`seedCblReplacementSource: invalid listId ${listId}`)
  }
  if (entries.length === 0) {
    throw new Error('seedCblReplacementSource: at least one entry is required')
  }
  const sourcePath = input.sourcePath ?? `e2e-fixture/${listId}.cbl`
  const values = entries
    .map(
      (entry, index) =>
        `(${listId}, ${index + 1}, '${escapeLiteral(entry.seriesName)}', '${escapeLiteral(entry.issueNumber)}', NOW())`,
    )
    .join(',\n')
  const sql = `
INSERT INTO public.cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
VALUES (${listId}, 'e2e-fixture/${listId}', '${escapeLiteral(revisionSha)}', NOW(), NOW(), NOW())
ON CONFLICT (id) DO UPDATE SET
  repository = EXCLUDED.repository,
  revision_sha = EXCLUDED.revision_sha,
  synced_at = NOW(),
  updated_at = NOW();
INSERT INTO public.cbl_source_lists
  (id, source_id, source_path, name, declared_issue_count, content_hash, revision_sha, active, created_at, updated_at)
VALUES
  (${listId}, ${listId}, '${escapeLiteral(sourcePath)}', '${escapeLiteral(name)}', ${entries.length}, '${escapeLiteral(contentHash)}', '${escapeLiteral(revisionSha)}', TRUE, NOW(), NOW())
ON CONFLICT (id) DO UPDATE SET
  source_id = EXCLUDED.source_id,
  source_path = EXCLUDED.source_path,
  name = EXCLUDED.name,
  declared_issue_count = EXCLUDED.declared_issue_count,
  content_hash = EXCLUDED.content_hash,
  revision_sha = EXCLUDED.revision_sha,
  active = TRUE,
  updated_at = NOW();
DELETE FROM public.cbl_source_entries WHERE list_id = ${listId};
INSERT INTO public.cbl_source_entries (list_id, position, series_name, issue_number, created_at)
VALUES ${values};
`
  try {
    execFileSync('psql', [databaseUrl(), '-v', 'ON_ERROR_STOP=1', '-q', '-c', sql], {
      stdio: ['ignore', 'pipe', 'pipe'],
    })
  } catch (error) {
    const stderr = (error as { stderr?: Buffer | string }).stderr?.toString() ?? String(error)
    throw new Error(
      `Failed to seed global CBL source fixture ${listId}. Point E2E_DATABASE_URL at the disposable e2e Postgres database.\n${stderr}`,
    )
  }
}

/** Console noise every fresh list produces: the Undo-snapshot probe 404s until a replacement commits. */
export const EXPECTED_FRESH_LIST_SNAPSHOT_404 = [
  { category: 'console', message: 'replacement-snapshots/latest' },
] as const
