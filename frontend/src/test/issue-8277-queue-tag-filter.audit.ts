/**
 * #8277 browser audit: My Comics exposes its tag filter on the main queue.
 *
 * The `Tags` trigger must be discoverable on a phone and on desktop without
 * opening the separate library discovery panel, the selection must narrow the
 * authoritative server read (not the loaded page), a zero-match selection must
 * settle into an honest empty state with a clear action, and clearing must
 * restore the full queue in server order.
 *
 * The queue and tag catalog respond from a bounded in-memory fixture, so the
 * assertions describe the product behavior, not provider data. No wall-clock
 * timing decides the result.
 */
import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'
import { FIXTURE_COVER_URL, installFixtures } from './rollStageFixtures'

const VIEWPORTS = [
  { width: 390, height: 700 },
  { width: 1440, height: 900 },
]

const PHYSICAL_TAG_ID = 11
const UNTOUCHED_TAG_ID = 13

interface QueueRow {
  id: number
  title: string
  queue_position: number
  tagIds: number[]
}

function makeRows(): QueueRow[] {
  return [
    { id: 101, title: 'Saga', queue_position: 1, tagIds: [PHYSICAL_TAG_ID] },
    { id: 102, title: 'Spawn', queue_position: 2, tagIds: [PHYSICAL_TAG_ID] },
    { id: 103, title: 'Sandman', queue_position: 3, tagIds: [] },
    { id: 104, title: 'Hellboy', queue_position: 4, tagIds: [] },
  ]
}

function threadPayload(row: QueueRow) {
  return {
    id: row.id,
    title: row.title,
    status: 'active',
    queue_position: row.queue_position,
    next_unread_issue_number: '1',
    issues_remaining: 5,
    total_issues: null,
    series_cover_image_url: FIXTURE_COVER_URL,
    series_metadata: null,
    is_blocked: false,
    blocking_reasons: [],
    notes: null,
    last_activity_at: null,
    created_at: '2024-01-01T00:00:00Z',
    manual_creator_credits: [],
    tags: [],
  }
}

function tag(id: number, name: string) {
  return {
    id,
    name,
    normalized_name: name,
    scope: 'private',
    owner_user_id: 1,
    color: '#DC2626',
    created_at: '2024-01-01T00:00:00Z',
    updated_at: '2024-01-01T00:00:00Z',
  }
}

async function openQueue(page: Page, viewport: { width: number; height: number }) {
  await installFixtures(page, { value: 6 })
  await page.setViewportSize(viewport)
}

for (const viewport of VIEWPORTS) {
  test(`#8277 Queue tag filter is discoverable, filters the server read, and clears at ${viewport.width}px`, async ({ page }) => {
    test.setTimeout(90_000)
    const rows = makeRows()
    /** Every `tags` parameter the queue read carried, in request order. */
    const tagRequests: (string | null)[] = []

    await openQueue(page, viewport)

    await page.route('**/api/v2/tags*', async (route) => {
      const url = new URL(route.request().url())
      if (url.pathname !== '/api/v2/tags') return route.fallback()
      return route.fulfill({
        json: {
          tags: [tag(PHYSICAL_TAG_ID, 'physical'), tag(12, 'digital'), tag(UNTOUCHED_TAG_ID, 'untouched')],
        },
      })
    })

    await page.route('**/api/v2/threads?*', async (route) => {
      const request = route.request()
      if (request.method() !== 'GET') return route.fallback()
      const url = new URL(request.url())
      if (url.pathname !== '/api/v2/threads') return route.fallback()
      if (url.searchParams.has('collection')) {
        return route.fulfill({
          json: { threads: [], next_page_token: null, active_count: 0, filtered_count: 0, excluded_count: 0 },
        })
      }
      const tagsParam = url.searchParams.get('tags')
      tagRequests.push(tagsParam)
      const selected = tagsParam ? tagsParam.split(',').map(Number) : []
      // The fixture mirrors the server contract: the selection narrows the
      // authoritative rows and the whole-queue count stays distinct.
      const filtered = selected.length
        ? rows.filter((row) => row.tagIds.some((id) => selected.includes(id)))
        : rows
      return route.fulfill({
        json: {
          threads: filtered.map(threadPayload),
          next_page_token: null,
          active_count: rows.length,
          filtered_count: filtered.length,
        },
      })
    })

    await page.route('**/v2/reading-order-groups:resolveMemberships', (route) => route.fulfill({ json: { memberships: [] } }))
    await page.route('**/v2/reading-boundaries', (route) => route.fulfill({ json: { evaluator: 'enabled', threads: {} } }))

    await page.goto('/queue')
    await expect(page.getByTestId('queue-thread-item')).toHaveCount(4)

    // 1. The trigger is discoverable in the control row without the library panel.
    const trigger = page.getByTestId('queue-tag-filter-trigger')
    await expect(trigger).toBeVisible()
    await expect(trigger).toHaveAttribute('aria-label', 'Filter by tags')

    // 2. Selecting the private physical tag narrows the server read.
    await trigger.click()
    const panel = page.getByRole('dialog', { name: 'Filter by tags' })
    await expect(panel).toBeVisible()
    await expect(panel.getByTestId('queue-tag-filter-rule')).toContainText('Matching any selected tag')
    await panel.getByTestId('queue-tag-filter-option').filter({ hasText: 'physical' }).click()

    await expect(page.getByTestId('queue-thread-item')).toHaveCount(2, { timeout: 15_000 })
    await expect(page.getByTestId('queue-thread-item').first()).toContainText('Saga')
    await expect(page.getByTestId('queue-result-count')).toHaveText('2 of 4 series')
    expect(tagRequests).toContain(String(PHYSICAL_TAG_ID))
    await expect(trigger).toHaveAttribute('aria-label', 'Tags, 1 active')

    // 3. Clearing the active selection restores the full queue.
    await trigger.click()
    await panel.getByTestId('queue-tag-filter-clear').click()
    await expect(page.getByTestId('queue-thread-item')).toHaveCount(4, { timeout: 15_000 })
    await expect(page.getByTestId('queue-result-count')).toHaveText('4 of 4 series')

    // 4. A selection with no match settles into an honest empty state, and
    // its clear action restores the queue again.
    await trigger.click()
    await panel.getByTestId('queue-tag-filter-option').filter({ hasText: 'untouched' }).click()
    await expect(page.getByTestId('queue-search-empty')).toBeVisible({ timeout: 15_000 })
    await expect(page.getByText('No active series match the selected tags.')).toBeVisible()
    const emptyClear = page.getByTestId('queue-clear-tag-filter')
    await expect(emptyClear).toBeVisible()
    await emptyClear.click()
    await expect(page.getByTestId('queue-thread-item')).toHaveCount(4, { timeout: 15_000 })
    await expect(page.getByTestId('queue-thread-item').first()).toContainText('Saga')
    await expect(page.getByTestId('queue-result-count')).toHaveText('4 of 4 series')
    await expect(trigger).toHaveAttribute('aria-label', 'Filter by tags')
    expect(tagRequests.at(-1)).toBeNull()
  })
}
