/**
 * Shared API and fixture helpers for the CBL replacement review specs.
 */
import { expect } from './fixtures'
import type { Page } from '@playwright/test'
import { getAuthToken } from './helpers'
import { Client } from 'pg'

/**
 * Test database URL. The `cbl_source_lists` / `cbl_sources` catalog is
 * ownership-free and shared, so the real replacement preview and commit
 * endpoints can only resolve a source once these rows exist in the test
 * database. Migrations create the tables empty, so each spec that drives the
 * real v2 replacement flow seeds the catalog rows it references.
 */
function testDatabaseUrl(): string {
  return (
    process.env.TEST_DATABASE_URL ??
    process.env.RUST_ROLL_TEST_DATABASE_URL ??
    'postgresql://comicpile:comicpile_password@localhost:5435/comicpile'
  )
}

/**
 * Seed one global CBL source list row plus its source entries and identity
 * mappings so the real v2 replacement preview and commit endpoints can resolve
 * `source_list_id`, run their source guards, and project source entries onto
 * the reader's actual issues. Idempotent: safe to call in every test that
 * references the same source id.
 *
 * `entries` maps each source entry to the canonical Issue it resolves to, so
 * the server's adoption projection sees them as adopted source rows rather
 * than unowned manual entries.
 */
export async function seedCblCatalog({
  sourceListId,
  sourcePath,
  contentHash,
  revisionSha,
  name,
  entries = [],
}: {
  sourceListId: number
  sourcePath: string
  contentHash: string
  revisionSha: string
  name: string
  entries?: Array<{
    externalId: string
    issueId: number
    seriesName: string
    issueNumber: string
    position: number
  }>
}): Promise<void> {
  const client = new Client({ connectionString: testDatabaseUrl() })
  await client.connect()
  try {
    // `cbl_sources.repository` is unique, so use a distinct repository per source
    // while keeping the real `shared/cbls` catalog naming convention.
    const repository = `shared/cbls/${sourceListId}`
    await client.query(
      `INSERT INTO public.cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
       VALUES ($1, $2, $3, NOW(), NOW(), NOW())
       ON CONFLICT (id) DO UPDATE SET revision_sha = EXCLUDED.revision_sha, repository = EXCLUDED.repository`,
      [sourceListId, repository, revisionSha],
    )
    await client.query(
      `INSERT INTO public.cbl_source_lists
        (id, source_id, source_path, name, declared_issue_count, content_hash, revision_sha, active, created_at, updated_at)
       VALUES ($1, $1, $2, $3, 1, $4, $5, TRUE, NOW(), NOW())
       ON CONFLICT (id) DO UPDATE SET
         source_path = EXCLUDED.source_path,
         name = EXCLUDED.name,
         content_hash = EXCLUDED.content_hash,
         revision_sha = EXCLUDED.revision_sha,
         active = TRUE`,
      [sourceListId, sourcePath, name, contentHash, revisionSha],
    )
    for (const [index, entry] of entries.entries()) {
      const externalId = `cbl-test-${sourceListId}-${entry.externalId}`
      const externalIdentityId = 100000 + sourceListId * 100 + index
      const mappingId = 200000 + sourceListId * 100 + index
      const entryId = 300000 + sourceListId * 100 + index
      await client.query(
        `INSERT INTO public.external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
         VALUES ($1, 'comicvine', 'issue', $2, '{}'::json, NOW(), NOW())
         ON CONFLICT (id) DO NOTHING`,
        [externalIdentityId, externalId],
      )
      await client.query(
        `INSERT INTO public.issue_external_identity_mappings (id, issue_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at, evidence_json)
         VALUES ($1, $2, $3, 'confirmed', 'fixture', 1.0, NOW(), NOW(), '{}'::json)
         ON CONFLICT (id) DO NOTHING`,
        [mappingId, entry.issueId, externalIdentityId],
      )
      await client.query(
        `INSERT INTO public.cbl_source_entries
          (id, list_id, "position", series_name, issue_number, external_issue_identity_id, created_at)
         VALUES ($1, $2, $3, $4, $5, $6, NOW())
         ON CONFLICT (id) DO UPDATE SET
           series_name = EXCLUDED.series_name,
           issue_number = EXCLUDED.issue_number,
           external_issue_identity_id = EXCLUDED.external_issue_identity_id`,
        [entryId, sourceListId, entry.position, entry.seriesName, entry.issueNumber, externalIdentityId],
      )
    }
  } finally {
    await client.end()
  }
}

export const catalogPage = (items: unknown[]) => ({ items, total: items.length, catalog_total: items.length })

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
