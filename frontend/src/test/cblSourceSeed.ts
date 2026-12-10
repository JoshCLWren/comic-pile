/**
 * Seed helper for CBL replacement browser tests.
 *
 * Replacement flows need a globally shared CBL source list, but no public HTTP
 * endpoint creates one (ingest is a separate path), so these tests seed the
 * catalog tables directly with psql. Each seeded entry resolves to an owned
 * Issue through the real title/issue-number fallback the adoption engine uses,
 * which keeps every assertion on the real v2 preview/commit/undo endpoints.
 *
 * The helper never mocks the network: the browser drives the real app against
 * the real native service and Postgres, and this only prepares the shared
 * catalog rows those endpoints read.
 */
import { execFileSync } from 'node:child_process'
import { randomBytes } from 'node:crypto'

/** One owned issue a seeded CBL source entry resolves against. */
export interface SeededCblEntry {
  /** Owned thread title used by title/issue-number fallback resolution. */
  seriesName: string
  /** Issue number used by title/issue-number fallback resolution. */
  issueNumber: string
}

export interface CblSourceSeedInput {
  /** Display name of the seeded shared CBL source list. */
  name: string
  /** Source path recorded on the list (defaults to `<name>.cbl`). */
  sourcePath?: string
  /** One entry per issue to seed into the source list. */
  entries: SeededCblEntry[]
}

export interface SeededCblSourceList {
  sourceListId: number
  sourceId: number
  contentHash: string
  revisionSha: string
  entryIds: number[]
}

function databaseUrl(): string {
  const url = process.env.RUST_ROLL_DATABASE_URL || process.env.DATABASE_URL
  if (!url) {
    throw new Error(
      'cblSourceSeed requires RUST_ROLL_DATABASE_URL or DATABASE_URL (via .env) and a psql client on PATH.',
    )
  }
  return url
}

function escapeSqlString(value: string): string {
  return value.replace(/'/g, "''")
}

function queryOne(sql: string): string {
  const output = execFileSync(
    'psql',
    [databaseUrl(), '-v', 'ON_ERROR_STOP=1', '-t', '-A', '-c', sql],
    { encoding: 'utf-8', maxBuffer: 8 * 1024 * 1024 },
  )
  return output.trim()
}

function queryRows(sql: string): string[] {
  const output = queryOne(sql)
  if (!output) return []
  return output.split(/\r?\n/).map((line) => line.trim()).filter(Boolean)
}

function insertSource(revisionSha: string): number {
  // `cbl_sources.repository` is unique, so every seed owns a fresh repository
  // identity instead of colliding with another seeded source in the same run.
  const rows = queryRows(
    `INSERT INTO cbl_sources (repository, revision_sha, synced_at, created_at, updated_at)
     VALUES ('psql-seed-${randomBytes(8).toString('hex')}', '${escapeSqlString(revisionSha)}', NOW(), NOW(), NOW())
     RETURNING id;`,
  )
  const first = rows[0]
  const id = Number(first)
  if (!Number.isInteger(id) || id <= 0) {
    throw new Error(`Failed to seed cbl_sources: unexpected psql output: ${first ?? '(empty)'}`)
  }
  return id
}

function insertExternalIdentity(externalId: string): number {
  const rows = queryRows(
    `INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, created_at, updated_at)
     VALUES ('comicvine', 'issue', '${escapeSqlString(externalId)}', '{}'::json, NOW(), NOW())
     RETURNING id;`,
  )
  const id = Number(rows[0])
  if (!Number.isInteger(id) || id <= 0) {
    throw new Error(`Failed to seed external_identities: unexpected psql output: ${rows[0] ?? '(empty)'}`)
  }
  return id
}

function insertSourceList(input: {
  sourceId: number
  sourcePath: string
  name: string
  entryCount: number
  contentHash: string
  revisionSha: string
}): number {
  const rows = queryRows(
    `INSERT INTO cbl_source_lists (source_id, source_path, name, declared_issue_count, content_hash, revision_sha, active, created_at, updated_at)
     VALUES (${input.sourceId}, '${escapeSqlString(input.sourcePath)}', '${escapeSqlString(input.name)}', ${input.entryCount}, '${escapeSqlString(input.contentHash)}', '${escapeSqlString(input.revisionSha)}', true, NOW(), NOW())
     RETURNING id;`,
  )
  const id = Number(rows[0])
  if (!Number.isInteger(id) || id <= 0) {
    throw new Error(`Failed to seed cbl_source_lists: unexpected psql output: ${rows[0] ?? '(empty)'}`)
  }
  return id
}

function insertEntry(listId: number, position: number, entry: SeededCblEntry, identityId: number): number {
  const rows = queryRows(
    `INSERT INTO cbl_source_entries (list_id, position, series_name, issue_number, external_issue_identity_id, created_at)
     VALUES (${listId}, ${position}, '${escapeSqlString(entry.seriesName)}', '${escapeSqlString(entry.issueNumber)}', ${identityId}, NOW())
     RETURNING id;`,
  )
  const id = Number(rows[0])
  if (!Number.isInteger(id) || id <= 0) {
    throw new Error(`Failed to seed cbl_source_entries: unexpected psql output: ${rows[0] ?? '(empty)'}`)
  }
  return id
}

/**
 * Seed one shared CBL source list whose entries resolve against owned issues.
 *
 * @param input - Display name and per-entry title/issue-number pairs. The
 *   entries must match existing owned issues by title/issue number, which is
 *   how the adoption engine resolves seeded entries (no Comic Vine mapping
 *   is required).
 * @returns The new source list identity and entry ids in entry order.
 */
export function seedCblSourceList(input: CblSourceSeedInput): SeededCblSourceList {
  if (!input.entries.length) throw new Error('seedCblSourceList requires at least one entry')
  const hex = randomBytes(8).toString('hex')
  const contentHash = `seed-hash-${hex}`.slice(0, 64)
  const revisionSha = `seed-revision-${hex}`.slice(0, 64)
  const sourcePath = input.sourcePath ?? `${input.name.replace(/\s+/g, ' ')}.cbl`
  const sourceId = insertSource(revisionSha)
  const entries = input.entries.map((entry, index) => ({
    externalId: `seed-${hex}-${index}`,
    entry,
  }))
  const identityIds = entries.map(({ externalId }) => insertExternalIdentity(externalId))
  const sourceListId = insertSourceList({
    sourceId,
    sourcePath,
    name: input.name,
    entryCount: input.entries.length,
    contentHash,
    revisionSha,
  })
  const entryIds = entries.map(({ entry }, index) =>
    insertEntry(sourceListId, index, entry, identityIds[index]),
  )
  return { sourceListId, sourceId, contentHash, revisionSha, entryIds }
}

/**
 * Rewrite the seeded source's content hash and revision sha, simulating a
 * shared-catalog refresh that lands after the review was opened.
 *
 * @param sourceListId - Source list id returned by seedCblSourceList.
 * @returns The new revision token pair.
 */
export function refreshSourceRevision(
  sourceListId: number,
): { contentHash: string; revisionSha: string } {
  const hex = randomBytes(8).toString('hex')
  const contentHash = `seed-refresh-${hex}`.slice(0, 64)
  const revisionSha = `seed-refresh-revision-${hex}`.slice(0, 64)
  queryOne(
    `UPDATE cbl_source_lists SET content_hash = '${escapeSqlString(contentHash)}', revision_sha = '${escapeSqlString(revisionSha)}', updated_at = NOW() WHERE id = ${sourceListId};`,
  )
  return { contentHash, revisionSha }
}
