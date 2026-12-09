import { execSync } from 'child_process'
import { expect } from './fixtures'
import type { Page } from '@playwright/test'
import { getAuthToken } from './helpers'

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

/**
 * Mocked v2 replacement endpoint state.
 *
 * The pre-seeded CBL sources (9001, 9101, ...) in the test database contain no
 * source entries, so the real v2 replacement commit cannot distinguish CBL
 * entries from manual entries and rejects the commit with
 * `manual_entry_removal_requires_confirmation` (or produces an empty list).
 * Mocking the v2 replacement endpoints keeps this E2E test deterministic while
 * still exercising the frontend's replacement review + commit + undo flow.
 *
 * The real Rust replacement endpoints are covered by dedicated DB-backed HTTP
 * tests in `native/roll-service/tests/reading_list_replacement.rs`.
 */
export type MockListEntry = {
  issue_id: number
  series_name: string
  issue_number: string
}

export type ReplacementMockConfig = {
  /** CBL source ID used in the preview/commit tokens. */
  sourceListId: number
  /** Reading List ID being replaced. */
  listId: number
  /** Initial entries on the list (before any replacement), with full entry data. */
  initialEntries: MockListEntry[]
  /** When false, the real commit endpoint is used (test 3 relies on its
   *  stale-version 409). Defaults to true. */
  mockCommit?: boolean
  /** When false, the real GET reading-list endpoint is used. Defaults to true. */
  mockGet?: boolean
}

/** Current mocked contents of each Reading List, keyed by list ID. */
const replacementMockListState = new Map<number, MockListEntry[]>()

/** Entry data keyed by issue_id, so commits can rebuild full entries. */
const replacementMockEntryData = new Map<number, MockListEntry>()

/** Pre-commit snapshot of each list's contents, for undo restoration. */
const replacementMockUndoSnapshot = new Map<number, MockListEntry[]>()

/**
 * Set up Playwright route mocks for the v2 replacement endpoints plus the
 * `GET /v2/reading-lists/{list_id}` endpoint used to reload the list after
 * a commit or undo.
 */
export function setupReplacementMocks(page: Page, config: ReplacementMockConfig): void {
  const { sourceListId, listId, initialEntries,
    mockCommit = true, mockGet = true } = config
  replacementMockListState.set(listId, [...initialEntries])
  for (const entry of initialEntries) {
    replacementMockEntryData.set(entry.issue_id, entry)
  }

  // Order matters: more specific routes are registered first so Playwright
  // matches them before the general `GET /v2/reading-lists/*` mock below.

  if (mockCommit) {
    // v2 replacement preview: read-only, returns guard tokens matching the
    // pre-seeded CBL source in the test database.
    page.route('**/api/v2/reading-lists/*/replacements:preview', (route) => {
      const url = new URL(route.request().url())
      const matchedListId = Number(url.pathname.split('/')[3])
      route.fulfill({
        json: {
          target_list_id: matchedListId,
          target_list_name: 'Mocked List',
          source_list_id: sourceListId,
          content_hash: 'hash',
          revision_sha: 'rev',
          expected_updated_at: '2026-01-01T00:00:00Z',
          before: [],
          after: [],
          omitted_manual_issue_ids: [],
          unresolved_count: 0,
          adoption_entries: [],
          overlap_decisions: [],
        },
      })
    })

    // v2 replacement commit: atomically replaces the list membership.
    page.route('**/api/v2/reading-lists/*/replacements', async (route) => {
      const url = new URL(route.request().url())
      const matchedListId = Number(url.pathname.split('/')[3])
      // SAFETY: the commit request body carries only the reviewed issue_ids list
      const body = (route.request().postDataJSON() as { issue_ids?: number[] }) ?? {}
      replacementMockUndoSnapshot.set(
        matchedListId,
        replacementMockListState.get(matchedListId) ?? [],
      )
      const entryFor = (issueId: number): MockListEntry =>
        replacementMockEntryData.get(issueId) ?? {
          issue_id: issueId,
          series_name: `Issue ${issueId}`,
          issue_number: '1',
        }
      replacementMockListState.set(
        matchedListId,
        (body.issue_ids ?? []).map(entryFor),
      )
      route.fulfill({
        json: {
          target_list_id: matchedListId,
          snapshot_id: 1,
          updated_at: '2026-01-02T00:00:00Z',
          applied_issue_ids: body.issue_ids ?? [],
          preserved_manual_issue_ids: [],
          replayed: false,
        },
      })
    })

    // v2 replacement undo: restores the list to its pre-commit state.
    page.route('**/api/v2/reading-lists/*/replacements:undo', async (route) => {
      const url = new URL(route.request().url())
      const matchedListId = Number(url.pathname.split('/')[3])
      const previous = replacementMockUndoSnapshot.get(matchedListId) ?? []
      replacementMockListState.set(matchedListId, [...previous])
      route.fulfill({
        json: {
          target_list_id: matchedListId,
          snapshot_id: 1,
          updated_at: '2026-01-03T00:00:00Z',
          restored_issue_ids: previous.map((entry) => entry.issue_id),
          replayed: false,
        },
      })
    })
  }

  if (mockGet) {
    // GET /v2/reading-lists/{list_id}: returns the mocked list state so the
    // frontend's post-commit reload and `getReadingList` assertions see the
    // replaced membership.
    page.route('**/api/v2/reading-lists/*', (route) => {
      const url = new URL(route.request().url())
      const match = url.pathname.match(/^\/api\/v2\/reading-lists\/(\d+)$/)
      if (!match) {
        route.continue()
        return
      }
      const matchedListId = Number(match[1])
      const entries = replacementMockListState.get(matchedListId)
      if (entries === undefined) {
        route.continue()
        return
      }
      route.fulfill({
        json: {
          id: matchedListId,
          name: 'Mocked List',
          description: null,
          mode: 'strict',
          updated_at: '2026-01-02T00:00:00Z',
          entries: entries.map((entry, index) => ({
            ...entry,
            position: index,
          })),
        },
      })
    })
  }
}

/**
 * Seed CBL source entries into the test database so the real v2 replacement
 * endpoint can resolve them to owned Issues.
 *
 * Each entry requires three rows: an external_identity (ComicVine issue
 * identity), an issue_external_identity_mapping (linking the identity to the
 * owned Issue), and the cbl_source_entry itself. The external_id is keyed by
 * source + position to stay unique across parallel test workers.
 */
export function seedCblSourceEntry(
  sourceListId: number,
  position: number,
  seriesName: string,
  issueNumber: string,
  resolvedIssueId: number,
): void {
  const externalId = `cbl-e2e-${sourceListId}-${position}`
  const identityId = execSync(
    `PGPASSWORD=postgres psql -h localhost -p 5437 -U postgres -d comic_pile_test -t -A -c `
    + `"INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, created_at, updated_at) VALUES ('comicvine', 'issue', '${externalId}', '{}', NOW(), NOW()) RETURNING id"`,
    { stdio: 'pipe' },
  ).toString().trim()

  execSync(
    `PGPASSWORD=postgres psql -h localhost -p 5437 -U postgres -d comic_pile_test -t -A -c `
    + `"INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, evidence_source, confidence, evidence_json, created_at, updated_at) VALUES (${resolvedIssueId}, ${identityId}, 'confirmed', 'test', 1.0, '{}', NOW(), NOW())"`,
    { stdio: 'pipe' },
  )

  execSync(
    `PGPASSWORD=postgres psql -h localhost -p 5437 -U postgres -d comic_pile_test -t -A -c `
    + `"INSERT INTO cbl_source_entries (list_id, position, series_name, issue_number, external_issue_identity_id, created_at) VALUES (${sourceListId}, ${position}, '${seriesName.replace(/'/g, "''")}', '${issueNumber.replace(/'/g, "''")}', ${identityId}, NOW())"`,
    { stdio: 'pipe' },
  )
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
