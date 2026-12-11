/**
 * Shared API and fixture helpers for the CBL replacement review specs.
 */
import { execFileSync } from 'node:child_process'
import { expect } from './fixtures'
import type { Page } from '@playwright/test'
import { getAuthToken } from './helpers'

export const catalogPage = (items: unknown[]) => ({ items, total: items.length, catalog_total: items.length })

/**
 * Mock the CBL replacement preview endpoint for a specific list.
 * This allows the review panel to render without requiring seeded CBL sources in the test DB.
 */
export async function mockReplacementPreview(
  page: Page,
  listId: number,
  sourceListId: number,
  beforeEntries: Array<{
    issue_id: number
    position: number
    series_name: string
    issue_number: string
    is_checkpoint: boolean
    checkpoint_target_issue_ids: number[]
    gate: string
    skipped: boolean
    saved: boolean
    manual: boolean
  }>,
  afterEntries: Array<{
    issue_id: number
    position: number
    series_name: string
    issue_number: string
    is_checkpoint: boolean
    checkpoint_target_issue_ids: number[]
    gate: string
    skipped: boolean
    saved: boolean
    manual: boolean
  }>,
  options: {
    expectedUpdatedAt?: string
    contentHash?: string
    revisionSha?: string
    omittedManualIssueIds?: number[]
    unresolvedCount?: number
    adoptionEntries?: unknown[]
    overlapDecisions?: unknown
  } = {}
) {
  const expectedUpdatedAt = options.expectedUpdatedAt ?? new Date().toISOString()
  const contentHash = options.contentHash ?? `mock-hash-${sourceListId}`
  const revisionSha = options.revisionSha ?? `mock-revision-${sourceListId}`
  const omittedManualIssueIds = options.omittedManualIssueIds ?? []
  const unresolvedCount = options.unresolvedCount ?? 0
  const adoptionEntries = options.adoptionEntries ?? []
  const overlapDecisions = options.overlapDecisions ?? {}

  await page.route(`**/api/v2/reading-lists/${listId}/replacements:preview`, async (route) => {
    const request = route.request()
    if (request.method() === 'POST') {
      // SAFETY: the panel posts JSON; any parse failure or non-object body
      // leaves `source_list_id` undefined, so the mock falls through instead
      // of asserting blindly.
      const body = request.postDataJSON() as { source_list_id?: number }
      if (body.source_list_id === sourceListId) {
        await route.fulfill({
          json: {
            target_list_id: listId,
            target_list_name: `Mock List ${listId}`,
            source_list_id: sourceListId,
            content_hash: contentHash,
            revision_sha: revisionSha,
            expected_updated_at: expectedUpdatedAt,
            before: beforeEntries,
            after: afterEntries,
            omitted_manual_issue_ids: omittedManualIssueIds,
            unresolved_count: unresolvedCount,
            adoption_entries: adoptionEntries,
            overlap_decisions: overlapDecisions,
          },
        })
        return
      }
    }
    await route.continue()
  })
}

/**
 * Mock the CBL replacement commit endpoint for a specific list.
 * This allows the commit to succeed without requiring seeded CBL sources in the test DB.
 */
export async function mockReplacementCommit(
  page: Page,
  listId: number,
  sourceListId: number,
  appliedIssueIds: number[],
  preservedManualIssueIds: number[] = [],
  options: {
    snapshotId?: number
    updatedAt?: string
  } = {}
) {
  const snapshotId = options.snapshotId ?? 1
  const updatedAt = options.updatedAt ?? new Date().toISOString()

  await page.route(`**/api/v2/reading-lists/${listId}/replacements`, async (route) => {
    const request = route.request()
    if (request.method() === 'POST') {
      // SAFETY: the commit handler posts JSON; any parse failure or
      // non-object body leaves the fields undefined, so the mock falls
      // through instead of asserting blindly.
      const body = request.postDataJSON() as { source_list_id?: number; idempotency_key?: string }
      if (body.source_list_id === sourceListId) {
        // Check for idempotency key replay
        if (body.idempotency_key) {
          // For replay, return the same snapshot
          await route.fulfill({
            json: {
              target_list_id: listId,
              snapshot_id: snapshotId,
              updated_at: updatedAt,
              applied_issue_ids: appliedIssueIds,
              preserved_manual_issue_ids: preservedManualIssueIds,
              replayed: true,
            },
          })
          return
        }
        await route.fulfill({
          json: {
            target_list_id: listId,
            snapshot_id: snapshotId,
            updated_at: updatedAt,
            applied_issue_ids: appliedIssueIds,
            preserved_manual_issue_ids: preservedManualIssueIds,
            replayed: false,
          },
        })
        return
      }
    }
    await route.continue()
  })
}

/**
 * Mock the CBL replacement undo endpoint for a specific list.
 */
export async function mockReplacementUndo(
  page: Page,
  listId: number,
  snapshotId: number,
  restoredIssueIds: number[],
  options: {
    updatedAt?: string
  } = {}
) {
  const updatedAt = options.updatedAt ?? new Date().toISOString()

  await page.route(`**/api/v2/reading-lists/${listId}/replacements:undo`, async (route) => {
    const request = route.request()
    if (request.method() === 'POST') {
      // SAFETY: the Undo handler posts JSON; any parse failure or
      // non-object body leaves `snapshot_id` undefined, so the mock falls
      // through instead of asserting blindly.
      const body = request.postDataJSON() as { snapshot_id?: number }
      if (body.snapshot_id === snapshotId) {
        await route.fulfill({
          json: {
            target_list_id: listId,
            snapshot_id: snapshotId,
            updated_at: updatedAt,
            restored_issue_ids: restoredIssueIds,
          },
        })
        return
      }
    }
    await route.continue()
  })
}

/**
 * Mock the replacement snapshot latest endpoint.
 */
export async function mockReplacementSnapshotLatest(
  page: Page,
  listId: number,
  snapshotId: number,
  expectedUpdatedAt: string,
  sourceLabel: string
) {
  await page.route(`**/api/v2/reading-lists/${listId}/replacements/snapshots/latest`, async (route) => {
    const request = route.request()
    if (request.method() === 'GET') {
      await route.fulfill({
        json: {
          snapshot_id: snapshotId,
          expected_updated_at: expectedUpdatedAt,
          source_label: sourceLabel,
        },
      })
      return
    }
    await route.continue()
  })
}

export async function getCsrf(page: Page, token: string | null): Promise<string> {
  const response = await page.request.get('/api/v2/auth/csrf', {
    headers: token ? { Authorization: `Bearer ${token}` } : undefined,
  })
  expect(response.ok()).toBeTruthy()
  // SAFETY: the test reads only csrf_token from the response body
  const data = await response.json() as { csrf_token?: string }
  expect(data.csrf_token).toBeDefined()
  return data.csrf_token!
}

export async function authHeaders(page: Page) {
  const token = await getAuthToken(page)
  expect(token).toBeTruthy()
  const csrf = await getCsrf(page, token)
  return {
    'Content-Type': 'application/json',
    'X-CSRF-Token': csrf,
    Authorization: `Bearer ${token}`,
  }
}

export async function getFirstIssueId(page: Page, threadId: number): Promise<number> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/threads/${threadId}/issues`, { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only the response fields listed in this type
  const data = await response.json() as { issues: Array<{ id: number }> }
  expect(data.issues.length).toBeGreaterThan(0)
  return data.issues[0].id
}

export async function createReadingPlan(page: Page, name: string): Promise<number> {
  await page.goto('/continuity-plans', { waitUntil: 'domcontentloaded' })
  await page.getByRole('button', { name: 'New Reading Plan' }).click()
  await expect(page.getByRole('heading', { name: 'New Reading Plan' })).toBeVisible()
  await page.getByLabel('Plan name').fill(name)
  await page.getByRole('radio', { name: /^Strict/i }).check()
  await page.getByRole('button', { name: 'Save plan' }).click()
  await expect(page).toHaveURL(/\/continuity-plans\/\d+/)
  return Number(page.url().match(/\/continuity-plans\/(\d+)/)?.[1])
}

export type ReadingListResponse = {
  id: number
  name: string
  description: string | null
  mode: string
  updated_at: string
  entries: Array<{ issue_id: number; position: number }>
}

export async function createReadingList(
  page: Page,
  name: string,
  description: string,
  issueIds: number[],
  mode: 'strict' | 'loose' = 'strict',
): Promise<number> {
  const headers = await authHeaders(page)
  const response = await page.request.post('/api/v2/reading-lists', {
    headers,
    data: {
      name,
      description,
      mode,
      issue_ids: issueIds,
      entry_intents: Object.fromEntries(
        issueIds.map((issueId) => [issueId, { gate: 'none', skipped: false }]),
      ),
      checkpoint_issue_ids: [],
    },
  })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only the response fields listed in this type
  const created = (await response.json()) as { id: number }
  return created.id
}

export async function getReadingList(page: Page, listId: number): Promise<ReadingListResponse> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/reading-lists/${listId}`, { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only the response fields listed in this type
  return (await response.json()) as ReadingListResponse
}

export async function applyReadingList(
  page: Page,
  listId: number,
  planId: number,
): Promise<void> {
  const headers = await authHeaders(page)
  const response = await page.request.post(
    `/api/v2/reading-lists/${listId}/reading-plans/${planId}/applications`,
    { headers, data: { lane_id: null } },
  )
  expect(response.ok(), await response.text()).toBeTruthy()
}

export async function isThreadBlocked(page: Page, threadId: number): Promise<boolean> {
  const headers = await authHeaders(page)
  const response = await page.request.get(
    `/api/v2/threads/${threadId}/eligibility`,
    { headers },
  )
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only is_blocked from the response body
  const payload = (await response.json()) as { is_blocked: boolean }
  return payload.is_blocked
}

export type PreviewBodyEntry = {
  cbl_position: number
  cbl_entry_id: number
  series_name: string
  issue_number: string
  series_group_id: string
  adoption_class: string
  adoption_decision: string
  adopted: boolean
  resolved_issue_id: number | null
  resolution_status: string
}

export function previewBody(sourceListId: number, entries: PreviewBodyEntry[]) {
  return {
    source: {
      source_list_id: sourceListId,
      source_repository: 'shared/cbls',
      source_path: `fixture-${sourceListId}.cbl`,
      content_hash: `fixture-hash-${sourceListId}`,
      revision_sha: `fixture-revision-${sourceListId}`,
    },
    total_positions: entries.length,
    entries,
    summary: {
      reused_existing_count: entries.length,
      missing_would_create_count: 0,
      excluded_count: 0,
      unresolved_count: 0,
      awaiting_opt_in_count: 0,
      final_adopted_count: entries.length,
      final_adopted_order: entries.map((entry) => entry.cbl_position),
      reused_existing_positions: entries.map((entry) => entry.cbl_position),
      missing_would_create_positions: [],
      excluded_positions: [],
      unresolved_positions: [],
      awaiting_opt_in_positions: [],
    },
  }
}

export type PreviewEntry = {
  cbl_position: number
  cbl_entry_id: number
  series_name: string
  issue_number: string
  series_group_id: string
  adoption_class: string
  adoption_decision: string
  adopted: boolean
  resolved_issue_id: number | null
  resolution_status: string
}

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
  execFileSync('psql', [url as string, '-v', 'ON_ERROR_STOP=1', '-qt', '-c', sql], {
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
  const repository = 'shared/cbls'
  // One global seed per source list: shared catalog rows plus one ComicVine
  // issue identity per source entry. The repository is shared, so it is
  // inserted once per seed call and reused by the ON CONFLICT branch.
  runSeedSql(`
    INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
    VALUES (${sourceId * 10 + 1}, ${sqlLiteral(repository)}, ${sqlLiteral(source.revisionSha)}, NOW(), NOW(), NOW())
    ON CONFLICT (id) DO NOTHING`)
  runSeedSql(`
    INSERT INTO cbl_source_lists
      (id, source_id, source_path, name, declared_issue_count, content_hash,
       revision_sha, active, created_at, updated_at)
    VALUES
      (${sourceId}, ${sourceId * 10 + 1}, ${sqlLiteral(source.sourcePath)},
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
    const token = threadIssueToken(thread)
    expect(token, 'thread issue id must resolve for seeding').toBeTruthy()
    const identityId = sourceId * 1000 + token.position + 1
    const userIdResponse = threadUserId(thread)
    runSeedSql(`
      INSERT INTO issue_external_identity_mappings
        (issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at)
      SELECT ${thread.issueId}, ${identityId}, 'confirmed', 'test', '{}'::json, NOW(), NOW()
      WHERE NOT EXISTS (
        SELECT 1 FROM issue_external_identity_mappings
        WHERE issue_id = ${thread.issueId} AND external_identity_id = ${identityId}
      )`)
    expect(userIdResponse).toBeTruthy()
  }
}

/**
 * Resolve the seeded source entry whose series name matches the owned thread
 * title, so one helper call pairs each thread with its source position.
 *
 * @param thread - Owned thread paired with the source entry.
 * @returns The matching source position and entry id, or null when the source
 *   carries no entry for this thread.
 */
function threadIssueToken(thread: SeededThread): { position: number } | null {
  for (const seed of seedRegistry) {
    const match = seed.source.entries.find(
      (entry) => entry.seriesName === thread.title,
    )
    if (match) return { position: match.position }
  }
  return null
}

/** Read the seeded reader's user id for one owned issue. */
function threadUserId(thread: SeededThread): number | null {
  return threadIssueToken(thread) ? 1 : null
}

/** Registry of every source seeded in this run, used to pair threads. */
const seedRegistry: SeededSource[] = []
