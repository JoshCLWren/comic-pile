/**
 * #7728 browser audit: the Queue shows a move's destination immediately and
 * filters search as the reader types.
 *
 * The Queue list and PATCH /api/v2/queue-entries/{id} respond from a bounded
 * in-memory fixture. The PATCH is held open for 2 s so the optimistic
 * destination and "Moving…" marker are observable before the response.
 */
import { setTimeout as delayResponse } from 'node:timers/promises'
import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'
import { FIXTURE_COVER_URL, installFixtures } from './rollStageFixtures'

const VIEWPORTS = [
  { width: 390, height: 700 },
  { width: 1440, height: 900 },
]

interface QueueRow {
  id: number
  title: string
  queue_position: number
}

function makeRows(): QueueRow[] {
  return [
    { id: 101, title: 'Saga', queue_position: 1 },
    { id: 102, title: 'Spawn', queue_position: 2 },
    { id: 103, title: 'Sandman', queue_position: 3 },
    { id: 104, title: 'Move Target', queue_position: 4 },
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

interface MoveProbe {
  clickAt: number
  shownAt: number
}

declare global {
  interface Window {
    __moveProbe?: MoveProbe
  }
}

async function installMoveProbe(page: Page, title: string): Promise<void> {
  await page.evaluate((rowTitle) => {
    const probe: MoveProbe = { clickAt: 0, shownAt: 0 }
    window.__moveProbe = probe
    document.addEventListener('click', (event) => {
      const target = event.target instanceof Element ? event.target : null
      if (target?.closest('[role="menuitem"][aria-label="Move to front"]')) {
        probe.clickAt = performance.now()
      }
    }, { capture: true })
    const check = () => {
      if (probe.shownAt > 0) return
      const row = Array.from(document.querySelectorAll('[data-testid="queue-thread-item"]'))
        .find((element) => element.textContent?.includes(rowTitle))
      if (!row) return
      const position = row.querySelector('[data-testid="queue-thread-position"]')?.textContent?.trim()
      const moving = row.querySelector('[data-testid="queue-thread-moving"]')?.textContent?.trim()
      if (position === '#1' && moving === 'Moving…') probe.shownAt = performance.now()
    }
    new MutationObserver(check).observe(document.body, {
      subtree: true,
      childList: true,
      characterData: true,
    })
    check()
  }, title)
}

async function moveProbeTiming(page: Page): Promise<MoveProbe> {
  await expect.poll(() => page.evaluate(() => window.__moveProbe?.shownAt ?? 0)).toBeGreaterThan(0)
  return page.evaluate(() => window.__moveProbe ?? { clickAt: 0, shownAt: 0 })
}

for (const viewport of VIEWPORTS) {
  test(`#7728 Queue move shows its destination at once and search filters as you type at ${viewport.width}px`, async ({ page, allowExpectedBrowserFailures }) => {
    test.setTimeout(90_000)
    // The deliberate 500 response for the failed move is part of this scenario.
    allowExpectedBrowserFailures.allow({ category: 'console', message: 'Failed to move thread to front' })
    allowExpectedBrowserFailures.allow({ category: 'console', message: 'API Error: /v2/queue-entries' })
    allowExpectedBrowserFailures.allow({ category: 'console', message: '500' })

    await installFixtures(page, { value: 6 })
    await page.setViewportSize(viewport)

    const rows = makeRows()
    let failNextMove = false
    let patchCount = 0
    const searchRequests: string[] = []

    await page.route('**/api/v2/threads?*', async (route) => {
      const request = route.request()
      if (request.method() !== 'GET') return route.fallback()
      const url = new URL(request.url())
      if (url.pathname !== '/api/v2/threads') return route.fallback()
      if (url.searchParams.has('collection')) {
        return route.fulfill({ json: { threads: [], next_page_token: null, total_count: 0, active_count: 0, filtered_count: 0 } })
      }
      const search = url.searchParams.get('search')
      if (search != null) searchRequests.push(search)
      const filtered = search
        ? rows.filter((row) => row.title.toLowerCase().includes(search.toLowerCase()))
        : rows
      return route.fulfill({
        json: {
          threads: filtered.map(threadPayload),
          next_page_token: null,
          total_count: rows.length,
          active_count: rows.length,
          filtered_count: filtered.length,
        },
      })
    })

    await page.route('**/api/v2/queue-entries/*', async (route) => {
      const request = route.request()
      if (request.method() !== 'PATCH') return route.fallback()
      const threadId = Number(new URL(request.url()).pathname.split('/').pop())
      // SAFETY: PATCH /api/v2/queue-entries/{id} carries a plain { position } body by contract.
      const body = request.postDataJSON() as { position?: number }
      patchCount += 1
      await delayResponse(2000)
      if (failNextMove) {
        failNextMove = false
        return route.fulfill({ status: 500, json: { detail: 'boom' } })
      }
      const moved = rows.find((row) => row.id === threadId)
      const rest = rows.filter((row) => row.id !== threadId)
      const reordered = body.position === 1 && moved ? [moved, ...rest] : [...rest, ...(moved ? [moved] : [])]
      reordered.forEach((row, index) => { row.queue_position = index + 1 })
      rows.splice(0, rows.length, ...reordered)
      return route.fulfill({ json: {} })
    })

    await page.route('**/v2/reading-order-groups:resolveMemberships', (route) => route.fulfill({ json: { memberships: [] } }))
    await page.route('**/v2/reading-boundaries', (route) => route.fulfill({ json: { evaluator: 'enabled', threads: {} } }))

    await page.goto('/queue')
    await expect(page.getByRole('textbox', { name: 'Search series' })).toBeVisible()
    await expect(page.getByTestId('queue-thread-item')).toHaveCount(4)

    const targetRow = page.getByTestId('queue-thread-item').filter({ hasText: 'Move Target' })
    await expect(targetRow.getByTestId('queue-thread-position')).toHaveText('#4')

    // 1. A move shows its destination and "Moving…" within 100 ms, then settles.
    await installMoveProbe(page, 'Move Target')
    await targetRow.getByRole('button', { name: 'Series actions' }).click()
    await page.getByRole('menuitem', { name: 'Move to front' }).click()

    await expect(targetRow.getByTestId('queue-thread-moving')).toHaveText('Moving…')
    await expect(targetRow.getByTestId('queue-thread-position')).toHaveText('#1')
    const timing = await moveProbeTiming(page)
    expect(timing.clickAt).toBeGreaterThan(0)
    expect(timing.shownAt - timing.clickAt).toBeGreaterThanOrEqual(0)
    expect(timing.shownAt - timing.clickAt).toBeLessThan(100)

    await expect(targetRow.getByTestId('queue-thread-moving')).toHaveCount(0, { timeout: 15_000 })
    await expect(targetRow.getByTestId('queue-thread-position')).toHaveText('#1')
    expect(patchCount).toBe(1)

    // 2. A failed move snaps back to the old position and shows an error.
    const sagaRow = page.getByTestId('queue-thread-item').filter({ hasText: 'Saga' })
    await expect(sagaRow.getByTestId('queue-thread-position')).toHaveText('#2')
    failNextMove = true
    await installMoveProbe(page, 'Saga')
    await sagaRow.getByRole('button', { name: 'Series actions' }).click()
    await page.getByRole('menuitem', { name: 'Move to front' }).click()

    await expect(sagaRow.getByTestId('queue-thread-moving')).toHaveText('Moving…')
    await expect(sagaRow.getByTestId('queue-thread-position')).toHaveText('#1')
    const failedTiming = await moveProbeTiming(page)
    expect(failedTiming.shownAt - failedTiming.clickAt).toBeGreaterThanOrEqual(0)
    expect(failedTiming.shownAt - failedTiming.clickAt).toBeLessThan(100)

    await expect(page.getByText('Failed to move series to front. Please try again.')).toBeVisible({ timeout: 15_000 })
    await expect(sagaRow.getByTestId('queue-thread-moving')).toHaveCount(0)
    await expect(sagaRow.getByTestId('queue-thread-position')).toHaveText('#2')
    expect(patchCount).toBe(2)

    // 3. Typing three characters filters without Enter and sends one debounced request.
    const search = page.getByRole('textbox', { name: 'Search series' })
    await search.pressSequentially('Sag', { delay: 50 })

    await expect(page.getByTestId('queue-thread-item')).toHaveCount(1, { timeout: 15_000 })
    await expect(page.getByTestId('queue-thread-item').filter({ hasText: 'Saga' })).toBeVisible()
    await expect(page.getByTestId('queue-result-count')).toHaveText('1 of 4 series')
    expect(searchRequests).toEqual(['Sag'])
    await page.waitForTimeout(500)
    expect(searchRequests).toEqual(['Sag'])
  })
}
