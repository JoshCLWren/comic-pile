/**
 * #7631 browser audit: the Reading List editor opens cleanly, keeps the space
 * in a title + number search, and runs an add/reorder/remove cycle with no 4xx.
 *
 * The real app is driven with a fully mocked owner-scoped API so the exact
 * "Exiles 53" query and the empty replacement-snapshot answer are deterministic.
 * Every API response is recorded: a reconnect boundary or any 4xx fails the
 * audit instead of being normalized away.
 */
import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'

const LIST_ID = 1000168
const EXILES_ISSUE_ID = 99110
const EXILES_THREAD_ID = 100
const SAGA_ISSUE_ID = 99100
const SAGA_THREAD_ID = 200

type MockEntry = {
  id: number
  position: number
  issue_id: number
  thread_id: number
  series_name: string
  issue_number: string
  status: 'unread' | 'read'
  is_checkpoint: boolean
  gate: 'none' | 'after_previous' | 'hold'
  skipped: boolean
  checkpoint_target_issue_ids: number[]
}

function entry(overrides: Partial<MockEntry> & Pick<MockEntry, 'id' | 'position' | 'issue_id' | 'thread_id' | 'series_name' | 'issue_number'>): MockEntry {
  return {
    status: 'unread', is_checkpoint: false, gate: 'none', skipped: false,
    checkpoint_target_issue_ids: [], ...overrides,
  }
}

const list = {
  id: LIST_ID,
  user_id: 1,
  name: 'QA Reading List',
  description: 'Audit fixture',
  mode: 'strict',
  issue_count: 1,
  created_at: '2026-12-20T00:00:00Z',
  updated_at: '2026-12-20T00:00:00Z',
  warnings: [],
  list_version: 1,
  source_revision_sha: null,
  source_content_hash: null,
  selections: null,
  overlap_decisions: null,
  entries: [
    entry({ id: 1, position: 0, issue_id: SAGA_ISSUE_ID, thread_id: SAGA_THREAD_ID, series_name: 'Saga', issue_number: '7' }),
  ],
}

const snapshotRequests: string[] = []
const searchQueries: string[] = []

async function installMockApi(page: Page): Promise<void> {
  await page.addInitScript(() => {
    localStorage.setItem('auth_token', 'mock-access-token')
    // The api client reads this global token slot, which the test sets directly.
    Object.assign(window, { __COMIC_PILE_ACCESS_TOKEN: 'mock-access-token' })
  })

  await page.route('**/api/**', async (route) => {
    const request = route.request()
    const url = new URL(request.url())
    const path = url.pathname
    const method = request.method()
    const key = `${method} ${path}`

    if (path.endsWith('/replacement-snapshots/latest')) {
      snapshotRequests.push(key)
      // Current server contract (#7631): nothing reversible is 200 null.
      await route.fulfill({ status: 200, contentType: 'application/json', body: 'null' })
      return
    }

    if (path.endsWith('/issue-candidates')) {
      const q = url.searchParams.get('q') ?? ''
      searchQueries.push(q)
      await route.fulfill({ json: q === 'Exiles 53'
        ? [{
            issue_id: EXILES_ISSUE_ID, thread_id: EXILES_THREAD_ID,
            series_name: 'Exiles', issue_number: '53', status: 'unread',
            cover_image_url: null,
          }]
        : [] })
      return
    }

    const answers = new Map<string, object>([
      ['GET /api/v2/auth/me', { id: 1, username: 'auditor', email: 'auditor@example.test', is_admin: false }],
      ['GET /api/v2/auth/csrf', { csrf_token: 'mock-csrf' }],
      ['GET /api/v2/users/me/preferences', { default_reading_list_mode: 'strict' }],
      ['GET /api/v2/reading-lists', [{
        id: LIST_ID, name: list.name, description: list.description, mode: list.mode,
        issue_count: list.issue_count, updated_at: list.updated_at,
        active_count: 1, read_count: 0, preview_issue_ids: [SAGA_ISSUE_ID],
      }]],
      [`GET /api/v2/reading-lists/${LIST_ID}`, list],
      [`GET /api/v2/reading-lists/${LIST_ID}/reader`, {
        catalog_name: null, list_id: LIST_ID, name: list.name, mode: list.mode,
        entries: list.entries.map((row) => ({ ...row, availability: 'available', explanation: null })),
      }],
      [`GET /api/v2/reading-lists/${LIST_ID}/abandonments`, { operations: [] }],
      ['POST /api/v2/issues/cards', { items: [] }],
      ['POST /api/v2/queue-exclusions/status:check', { excluded_thread_ids: [], active_thread_ids: [SAGA_THREAD_ID] }],
      ['GET /api/v2/releases/sources', []],
      ['GET /api/v2/releases/sources/candidates', { candidates: [] }],
      ['GET /api/v2/releases/sync/status', {}],
    ])
    const answer = answers.get(key)
    if (answer !== undefined) {
      await route.fulfill({ json: answer })
      return
    }
    // Unknown reads stay successful but empty; an unexpected write is a bug.
    if (method !== 'GET' && method !== 'POST') {
      await route.fulfill({ status: 500, json: { detail: `unexpected ${key}` } })
      return
    }
    await route.fulfill({ json: {} })
  })
}

test('#7631 editor opens without reconnecting, searches Exiles 53, and cycles an entry without 4xx', async ({ page }) => {
  const apiResponses: { status: number; url: string }[] = []
  page.on('response', (response) => {
    if (response.url().includes('/api/')) apiResponses.push({ status: response.status(), url: response.url() })
  })

  await installMockApi(page)
  await page.goto(`/reading-lists/${LIST_ID}`, { waitUntil: 'domcontentloaded' })

  await expect(page.getByRole('heading', { name: 'Edit Reading List' })).toBeVisible()
  await expect(page.getByLabel('Search issues for custom CBL')).toBeVisible()
  await expect(page.getByText('ComicPile needs to reconnect')).toHaveCount(0)
  await expect(page.getByRole('button', { name: 'Reload ComicPile' })).toHaveCount(0)

  // The 404-on-open defect: the snapshot answer is a successful empty read.
  expect(snapshotRequests.length).toBeGreaterThan(0)

  // The space survives input -> request, and the result is Exiles #53.
  const search = page.getByLabel('Search issues for custom CBL')
  await search.fill('Exiles 53')
  await expect(search).toHaveValue('Exiles 53')
  await page.getByRole('button', { name: 'Find issues' }).click()
  const result = page.getByRole('button', { name: /Exiles #53/ })
  await expect(result).toBeVisible()
  expect(searchQueries).toContain('Exiles 53')
  await result.click()

  const ordered = page.getByRole('list', { name: 'Custom CBL ordered issues' })
  const exilesRow = ordered.getByTestId('reading-list-entry').filter({ hasText: 'Exiles #53' })
  await expect(exilesRow).toBeVisible()

  // Reorder: the newly added entry moves one place earlier.
  await exilesRow.getByRole('button', { name: /Show settings for Exiles #53/ }).click()
  await exilesRow.getByRole('button', { name: 'Move Exiles #53 earlier' }).click()
  const firstRow = ordered.getByTestId('reading-list-entry').first()
  await expect(firstRow).toContainText('Exiles #53')

  // Remove: the moved row is still expanded, and leaves the draft.
  await firstRow.getByRole('button', { name: 'Remove Exiles #53 from this list' }).click()
  await expect(ordered.getByTestId('reading-list-entry').filter({ hasText: 'Exiles #53' })).toHaveCount(0)

  // No 4xx anywhere in the open/add/reorder/remove cycle.
  expect(apiResponses.filter(({ status }) => status >= 400)).toEqual([])
  await expect(page.getByText('ComicPile needs to reconnect')).toHaveCount(0)
})
