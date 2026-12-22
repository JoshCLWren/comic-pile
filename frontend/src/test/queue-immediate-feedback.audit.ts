/**
 * #7728 browser audit: the Queue shows a move's destination immediately and
 * filters search as the reader types.
 *
 * The Queue list and PATCH /api/v2/queue-entries/{id} respond from a bounded
 * in-memory fixture. Each PATCH is held on a promise the test controls, so the
 * optimistic destination and "Moving…" marker are checked while the request is
 * provably still pending. No wall-clock timing decides the result.
 */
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

interface PatchGate {
  /** Resolves when the PATCH reached the route and is being held. */
  held: Promise<void>
  /** Resolves when the test releases the held PATCH. */
  released: Promise<void>
  markHeld: () => void
  release: () => void
}

let nextPatchGate: PatchGate | null = null

function holdNextPatch(): PatchGate {
  let markHeld!: () => void
  let release!: () => void
  const held = new Promise<void>((resolve) => { markHeld = resolve })
  const released = new Promise<void>((resolve) => { release = resolve })
  const gate: PatchGate = { held, released, markHeld: () => markHeld(), release: () => release() }
  nextPatchGate = gate
  return gate
}

async function openQueue(page: Page, viewport: { width: number; height: number }) {
  await installFixtures(page, { value: 6 })
  await page.setViewportSize(viewport)
}

for (const viewport of VIEWPORTS) {
  test(`#7728 Queue move shows its destination at once and search filters as you type at ${viewport.width}px`, async ({ page, allowExpectedBrowserFailures }) => {
    test.setTimeout(90_000)
    // The deliberate 500 response for the failed move is part of this scenario.
    allowExpectedBrowserFailures.allow({ category: 'console', message: 'Failed to move thread to front' })
    allowExpectedBrowserFailures.allow({ category: 'console', message: 'API Error: /v2/queue-entries' })
    allowExpectedBrowserFailures.allow({ category: 'console', message: '500' })

    const rows = makeRows()
    let failNextMove = false
    let patchCount = 0
    const searchRequests: string[] = []

    await openQueue(page, viewport)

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
      const gate = nextPatchGate
      if (!gate) throw new Error('PATCH arrived without a test hold')
      nextPatchGate = null
      gate.markHeld()
      await gate.released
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

    // 1. A move shows its destination and "Moving…" while the PATCH is held, then settles.
    const successGate = holdNextPatch()
    await targetRow.getByRole('button', { name: 'Series actions' }).click()
    await page.getByRole('menuitem', { name: 'Move to front' }).click()

    await successGate.held
    await expect(targetRow.getByTestId('queue-thread-moving')).toHaveText('Moving…')
    await expect(targetRow.getByTestId('queue-thread-position')).toHaveText('#1')
    expect(patchCount).toBe(1)

    successGate.release()

    await expect(targetRow.getByTestId('queue-thread-moving')).toHaveCount(0, { timeout: 15_000 })
    await expect(targetRow.getByTestId('queue-thread-position')).toHaveText('#1')
    expect(patchCount).toBe(1)

    // 2. A failed move snaps back to the old position and shows an error.
    const sagaRow = page.getByTestId('queue-thread-item').filter({ hasText: 'Saga' })
    await expect(sagaRow.getByTestId('queue-thread-position')).toHaveText('#2')
    failNextMove = true
    const failureGate = holdNextPatch()
    await sagaRow.getByRole('button', { name: 'Series actions' }).click()
    await page.getByRole('menuitem', { name: 'Move to front' }).click()

    await failureGate.held
    await expect(sagaRow.getByTestId('queue-thread-moving')).toHaveText('Moving…')
    await expect(sagaRow.getByTestId('queue-thread-position')).toHaveText('#1')
    expect(patchCount).toBe(2)

    failureGate.release()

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
  })
}
