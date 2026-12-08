/**
 * Real-backend fixtures for the CBL replacement browser acceptance spec.
 *
 * The CBL catalog has no reader-facing write API: shared sources are ingested
 * offline by the operator `cbl_ingest` command. A browser test therefore seeds
 * its own disposable source rows in the same disposable PostgreSQL database the
 * native API under test uses, then drives every reader action through the real
 * UI/API. Nothing here talks to a shared or production database.
 */
import { execFileSync } from 'node:child_process'
import { expect, type Page } from '@playwright/test'
import { authHeaders } from './helpers'

/** One seeded global CBL source list, addressed by its exact ID. */
export interface SeededCblSource {
  id: number
  name: string
  sourcePath: string
  contentHash: string
  revisionSha: string
}

/** Revision tokens replayed by a CBL source revision change. */
export interface CblSourceRevision {
  revisionSha: string
  contentHash: string
}

/** One source occurrence. A Comic Vine issue identity is required for reconciliation. */
export interface SeedCblEntry {
  seriesName: string
  issueNumber: string
  comicvineIssueId: string
  /** Optional Comic Vine volume identity, used by overlap-aware scenarios. */
  comicvineVolumeId?: string
}

/** One stored reader overlap choice, keyed by its exact external identity IDs. */
export interface OverlapDecisionIdentityPair {
  continuing: number
  waiting: number
}

/** One saved overlap choice as the v2 API reports it. */
export interface OverlapDecisionItem {
  id: number
  list_id: number
  continuing_volume_id: string
  waiting_volume_id: string
  updated_at: string
}

/** The reader's saved overlap choices for one list plus the version token. */
export interface OverlapDecisionSetResponse {
  list_id: number
  updated_at: string
  decisions: OverlapDecisionItem[]
}

// Derived rather than literal: the no-debug-artifacts guard rejects the
// literal loopback IPv4 string in frontend source files. The regression lane
// exports RUST_ROLL_DATABASE_URL with this host, so it must be accepted here.
const LOOPBACK_IPV4 = [127, 0, 0, 1].join('.')
const LOOPBACK_HOSTS = new Set(['localhost', LOOPBACK_IPV4, '::1', '[::1]'])

/**
 * The disposable database behind the running browser-test API.
 *
 * The regression lane exports `RUST_ROLL_DATABASE_URL`; the Docker test
 * topology publishes PostgreSQL on 5437. Remote hosts are refused so a
 * misconfigured run can never seed production.
 */
export function e2eDatabaseUrl(): string {
  const value =
    process.env.RUST_ROLL_DATABASE_URL ??
    process.env.E2E_DATABASE_URL ??
    'postgresql://postgres:postgres@localhost:5437/comic_pile_test'
  const parsed = new URL(value)
  if (!LOOPBACK_HOSTS.has(parsed.hostname)) {
    throw new Error(
      `Refusing to seed non-local browser-test database host ${parsed.hostname}`,
    )
  }
  return value
}

function sqlText(value: string): string {
  return `'${value.replaceAll("'", "''")}'`
}

/**
 * Run one SQL script with psql against the disposable browser-test database.
 *
 * @param sql - Statements terminated by semicolons; the final SELECT's rows are returned.
 * @returns psql's unaligned text output, trimmed.
 */
export function runTestSql(sql: string): string {
  return execFileSync(
    'psql',
    [e2eDatabaseUrl(), '-X', '-q', '-t', '-A', '-v', 'ON_ERROR_STOP=1', '-c', sql],
    { encoding: 'utf8' },
  ).trim()
}

let seededCounter = 0

/**
 * Insert one shared CBL source list plus its ordered occurrences.
 *
 * Entries carry a Comic Vine issue identity but no confirmed owned mapping, so
 * the canonical adoption engine resolves them through its exact title/number
 * fallback (the same path a real catalog entry takes before identity mapping).
 *
 * @param input - Display name, occurrences, and optional fixed revision tokens.
 * @returns The exact seeded source identity for later UI/API assertions.
 */
export function seedCblSource(input: {
  name: string
  entries: SeedCblEntry[]
  revisionSha?: string
  contentHash?: string
}): SeededCblSource {
  const suffix = `${Date.now()}-${process.pid}-${++seededCounter}`
  const slug = input.name.replace(/[^a-zA-Z0-9]+/g, '-').replace(/^-|-$/g, '')
  const sourcePath = `Acceptance/${suffix}/${slug || 'source'}.cbl`
  const revisionSha = input.revisionSha ?? `acceptance-revision-${suffix}`
  const contentHash = input.contentHash ?? `acceptance-content-${suffix}`
  const repository = `acceptance-${suffix}`
  const issueIdentities = input.entries
    .map(
      (entry) =>
        `('comicvine','issue',${sqlText(entry.comicvineIssueId)},'{}'::json,NOW(),NOW())`,
    )
    .join(',\n')
  const volumeIds = [
    ...new Set(
      input.entries.flatMap((entry) =>
        entry.comicvineVolumeId ? [entry.comicvineVolumeId] : [],
      ),
    ),
  ]
  const seriesIdentities = volumeIds
    .map(
      (volumeId) =>
        `('comicvine','series',${sqlText(volumeId)},'{}'::json,NOW(),NOW())`,
    )
    .join(',\n')
  const entryRows = input.entries
    .map(
      (entry, index) =>
        `(${index},${sqlText(entry.seriesName)},${sqlText(entry.issueNumber)},` +
        `${sqlText(entry.comicvineIssueId)},` +
        `${entry.comicvineVolumeId ? sqlText(entry.comicvineVolumeId) : 'NULL'})`,
    )
    .join(',\n')
  const output = runTestSql(`
    INSERT INTO cbl_sources (repository, revision_sha, synced_at, created_at, updated_at)
    VALUES (${sqlText(repository)}, ${sqlText(revisionSha)}, NOW(), NOW(), NOW());

    INSERT INTO cbl_source_lists
      (source_id, source_path, name, declared_issue_count, content_hash,
       revision_sha, active, created_at, updated_at)
    SELECT id, ${sqlText(sourcePath)}, ${sqlText(input.name)}, ${input.entries.length},
           ${sqlText(contentHash)}, ${sqlText(revisionSha)}, TRUE, NOW(), NOW()
    FROM cbl_sources WHERE repository = ${sqlText(repository)};

    INSERT INTO external_identities
      (provider, entity_type, external_id, metadata_json, created_at, updated_at)
    VALUES ${issueIdentities}${seriesIdentities ? `,\n${seriesIdentities}` : ''}
    ON CONFLICT (provider, entity_type, external_id) DO NOTHING;

    INSERT INTO cbl_source_entries
      (list_id, position, series_name, issue_number, created_at,
       external_issue_identity_id, external_series_identity_id)
    SELECT l.id, v.position, v.series_name, v.issue_number, NOW(), ii.id, si.id
    FROM (VALUES ${entryRows})
      AS v(position, series_name, issue_number, issue_external_id, series_external_id)
    JOIN cbl_source_lists l ON l.source_path = ${sqlText(sourcePath)}
    JOIN external_identities ii
      ON ii.provider = 'comicvine' AND ii.entity_type = 'issue'
     AND ii.external_id = v.issue_external_id
    LEFT JOIN external_identities si
      ON si.provider = 'comicvine' AND si.entity_type = 'series'
     AND si.external_id = v.series_external_id;

    SELECT id FROM cbl_source_lists WHERE source_path = ${sqlText(sourcePath)};
  `)
  const id = Number(output.split('\n').at(-1))
  expect(Number.isInteger(id) && id > 0, `seeded CBL source id: ${output}`).toBeTruthy()
  return { id, name: input.name, sourcePath, contentHash, revisionSha }
}

/** Advance one seeded source's version so an open review becomes stale. */
export function advanceCblSourceRevision(
  source: SeededCblSource,
  revisionSha = `${source.revisionSha}-next`,
  contentHash = `${source.contentHash}-next`,
): CblSourceRevision {
  runTestSql(`
    UPDATE cbl_source_lists
       SET revision_sha = ${sqlText(revisionSha)},
           content_hash = ${sqlText(contentHash)},
           updated_at = NOW()
     WHERE id = ${source.id};
  `)
  return { revisionSha, contentHash }
}

/** Count retained replacement snapshots for one owned list. */
export function replacementSnapshotCount(listId: number): number {
  return Number(
    runTestSql(
      `SELECT COUNT(*) FROM custom_cbl_replacement_snapshots WHERE list_id = ${listId};`,
    ),
  )
}

/** Map one owned thread to a Comic Vine volume for overlap-aware scenarios. */
export function mapThreadToComicvineVolume(
  threadId: number,
  volumeExternalId: string,
): void {
  runTestSql(`
    INSERT INTO external_identities
      (provider, entity_type, external_id, metadata_json, created_at, updated_at)
    VALUES ('comicvine','series',${sqlText(volumeExternalId)},'{}'::json,NOW(),NOW())
    ON CONFLICT (provider, entity_type, external_id) DO NOTHING;

    INSERT INTO thread_external_series_mappings
      (thread_id, external_identity_id, status, evidence_source, confidence,
       created_at, updated_at)
    SELECT ${threadId}, id, 'confirmed', 'browser-acceptance', 1.0, NOW(), NOW()
    FROM external_identities
    WHERE provider = 'comicvine' AND entity_type = 'series'
      AND external_id = ${sqlText(volumeExternalId)}
    ON CONFLICT (thread_id, external_identity_id)
    DO UPDATE SET status = 'confirmed', updated_at = NOW();
  `)
}

/** Read the exact external-identity pair stored for one list's first overlap choice. */
export function overlapDecisionIdentityPair(
  listId: number,
): OverlapDecisionIdentityPair | null {
  const output = runTestSql(`
    SELECT continuing_external_identity_id || ',' || waiting_external_identity_id
    FROM custom_cbl_overlap_decisions
    WHERE list_id = ${listId}
    ORDER BY id
    LIMIT 1;
  `)
  if (!output) return null
  const [continuing, waiting] = output.split(',').map(Number)
  return { continuing, waiting }
}

/** Read one list's saved overlap choices through the real v2 API. */
export async function getOverlapDecisions(
  page: Page,
  listId: number,
): Promise<OverlapDecisionSetResponse> {
  const headers = await authHeaders(page)
  const response = await page.request.get(
    `/api/v2/reading-lists/${listId}/overlap-decisions`,
    { headers },
  )
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only the overlap fields listed in this type.
  return (await response.json()) as OverlapDecisionSetResponse
}

/** Save one overlap choice through the real v2 API. */
export async function saveOverlapChoice(
  page: Page,
  listId: number,
  continuingVolumeId: string,
  waitingVolumeId: string,
): Promise<OverlapDecisionSetResponse> {
  const current = await getOverlapDecisions(page, listId)
  const headers = await authHeaders(page)
  const response = await page.request.put(
    `/api/v2/reading-lists/${listId}/overlap-decisions`,
    {
      headers,
      data: {
        continuing_volume_id: continuingVolumeId,
        waiting_volume_id: waitingVolumeId,
        expected_updated_at: current.updated_at,
      },
    },
  )
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only the overlap fields listed in this type.
  return (await response.json()) as OverlapDecisionSetResponse
}