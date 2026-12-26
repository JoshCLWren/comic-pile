/**
 * #7514 browser audit: a Queue move updates the Queue from its reply alone.
 *
 * The real app opens the Queue on deterministic fixtures. The test moves the
 * last series to the front. The PATCH reply carries the first Queue page and
 * the Roll pool the move committed, so the page must show the new order and
 * start no Queue, die-state or eligible-pool read after the move. The dice
 * audits hold `POST /api/v2/roll/offer` for 2 s. A Queue move sends no offer,
 * so this audit holds any offer and checks that none arrived. Request and
 * settle times come from `performance.now()` inside the page.
 */
import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'
import { FIXTURE_COVER_URL, installFixtures } from './rollStageFixtures'

/** The new order shows within one frame budget after the reply ends. */
const SETTLE_BUDGET_MS = 500

const VIEWPORTS = [
  { name: 'phone-390x844', width: 390, height: 844 },
  { name: 'desktop-1440x900', width: 1440, height: 900 },
] as const

const ROWS = [
  { id: 101, title: 'Saga' },
  { id: 102, title: 'Spawn' },
  { id: 103, title: 'Sandman' },
  { id: 104, title: 'Move Target' },
] as const

function threadPayload(row: { id: number; title: string }, position: number) {
  return {
    id: row.id, title: row.title, status: 'active', queue_position: position,
    next_unread_issue_number: '1', issues_remaining: 5, total_issues: null,
    series_cover_image_url: FIXTURE_COVER_URL, series_metadata: null, is_blocked: false,
    blocking_reasons: [], notes: null, last_activity_at: null,
    created_at: '2024-01-01T00:00:00Z', manual_creator_credits: [], tags: [],
  }
}

function queuePage(rows: readonly { id: number; title: string }[]) {
  return {
    threads: rows.map((row, index) => threadPayload(row, index + 1)),
    next_page_token: null, total_count: rows.length, active_count: rows.length, filtered_count: rows.length,
  }
}

const MOVED = [ROWS[3], ROWS[0], ROWS[1], ROWS[2]]

/** The move reply: the entry plus what the move committed (#7514). */
const MOVE_REPLY = {
  thread_id: 104, position: 1, ordering_version: 2,
  die_state: { die: 6, default_die: 6, ladder: [4, 6, 8, 10, 12, 20], last_roll: null },
  eligible_issue_ids: {
    die: 6, pool_version: 99, pool_reason: 'ready', graph_status: 'ok', face_plan: null,
    thread_ids: MOVED.map((row) => row.id), issue_ids: MOVED.map((row) => row.id * 10),
  },
  pool_version: 99,
  snoozed_thread_ids: [],
  queue_page: queuePage(MOVED),
}

interface PageTimeline {
  moveAt: number | null
  patchDoneAt: number | null
  settledAt: number | null
  requests: { url: string; at: number }[]
}

declare global {
  interface Window {
    /** In-page timeline this audit reads back (#7514). */
    __queue7514?: PageTimeline
  }
}

/** Record every request start, the move tap, the PATCH end and the settled row. */
async function installTimeline(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const timeline: PageTimeline = { moveAt: null, patchDoneAt: null, settledAt: null, requests: [] }
    window.__queue7514 = timeline
    const open = XMLHttpRequest.prototype.open
    XMLHttpRequest.prototype.open = function patchedOpen(
      this: XMLHttpRequest,
      ...args: [method: string, url: string | URL, async?: boolean, username?: string | null, password?: string | null]
    ): void {
      const [method, url] = args
      const href = String(url)
      this.addEventListener('loadstart', () => timeline.requests.push({ url: `${method} ${href}`, at: performance.now() }))
      if (method === 'PATCH' && href.includes('/queue-entries/')) {
        timeline.moveAt ??= performance.now()
        this.addEventListener('loadend', () => { timeline.patchDoneAt = performance.now() })
      }
      open.call(this, method, url, args[2] ?? true, args[3], args[4])
    }
    document.addEventListener('pointerdown', ({ target }) => {
      if (target instanceof Element && target.closest('[role="menuitem"]')?.textContent?.includes('Move to front')) {
        timeline.moveAt ??= performance.now()
      }
    }, { capture: true })
    new MutationObserver(() => {
      if (timeline.patchDoneAt == null || timeline.settledAt != null) return
      const first = document.querySelector('[data-testid="queue-thread-item"]')
      const moving = document.querySelector('[data-testid="queue-thread-moving"]')
      if (first?.textContent?.includes('Move Target') && !moving) timeline.settledAt = performance.now()
    }).observe(document, { childList: true, subtree: true, characterData: true })
  })
}

/** The Queue and Roll reads that started after the move tap. */
function readsAfterMove(timeline: PageTimeline): string[] {
  const moveAt = timeline.moveAt ?? Number.POSITIVE_INFINITY
  return timeline.requests
    .filter((request) => request.at >= moveAt && request.url.startsWith('GET '))
    .map((request) => request.url.replace(/^(\w+) .*?(\/api\/[^?]*).*$/, '$1 $2'))
    .filter((url) => url.endsWith('/v2/threads') || url.endsWith('/roll/die-state') || url.endsWith('/roll/eligible-issue-ids'))
}

async function readTimeline(page: Page): Promise<PageTimeline> {
  const raw = await page.evaluate(() => JSON.stringify(window.__queue7514))
  return JSON.parse(raw)
}

/** Two frames, twice, so a read scheduled on an animation frame has started. */
async function settleFrames(page: Page): Promise<void> {
  for (let round = 0; round < 2; round += 1) {
    await page.evaluate(() => new Promise<void>((resolve) => {
      requestAnimationFrame(() => requestAnimationFrame(() => resolve()))
    }))
  }
}

for (const viewport of VIEWPORTS) {
  test(`#7514 a Queue move updates the Queue from its reply at ${viewport.name}`, async ({ page }) => {
    test.setTimeout(90_000)
    await installTimeline(page)
    await installFixtures(page, { value: 6 })
    await page.setViewportSize({ width: viewport.width, height: viewport.height })
    let offers = 0
    const offerHeld = new Promise<void>(() => {})
    await page.route('**/api/v2/roll/offer', async (route) => {
      if (route.request().method() !== 'POST') return route.fallback()
      offers += 1
      await offerHeld
    })
    let patches = 0
    await page.route('**/api/v2/threads?*', async (route) => {
      const url = new URL(route.request().url())
      if (route.request().method() !== 'GET' || url.pathname !== '/api/v2/threads') return route.fallback()
      if (url.searchParams.has('collection')) return route.fulfill({ json: queuePage([]) })
      return route.fulfill({ json: queuePage(patches > 0 ? MOVED : ROWS) })
    })
    await page.route('**/api/v2/queue-entries/*', async (route) => {
      if (route.request().method() !== 'PATCH') return route.fallback()
      patches += 1
      return route.fulfill({ json: MOVE_REPLY })
    })
    await page.route('**/v2/reading-order-groups:resolveMemberships', (route) => route.fulfill({ json: { memberships: [] } }))
    await page.route('**/v2/reading-boundaries', (route) => route.fulfill({ json: { evaluator: 'enabled', threads: {} } }))

    await page.goto('/queue')
    const items = page.getByTestId('queue-thread-item')
    await expect(items).toHaveCount(4, { timeout: 15_000 })
    const target = items.filter({ hasText: 'Move Target' })
    await expect(target.getByTestId('queue-thread-position')).toHaveText('#4')
    await settleFrames(page)

    const actions = target.getByRole('button', { name: 'Series actions' })
    await expect(actions).toBeEnabled()
    await actions.click()
    await page.getByRole('menuitem', { name: 'Move to front' }).click()
    await expect.poll(() => page.evaluate(() => window.__queue7514?.settledAt ?? null), { timeout: 15_000 }).not.toBeNull()
    await settleFrames(page)

    // The new order shows, with the moved series first and its id intact.
    await expect(items.first()).toContainText('Move Target')
    await expect(target.getByTestId('queue-thread-position')).toHaveText('#1')
    await expect(items.filter({ hasText: 'Saga' }).getByTestId('queue-thread-position')).toHaveText('#2')
    await expect(target.getByTestId('queue-thread-moving')).toHaveCount(0)
    const box = await items.first().boundingBox()
    expect(box?.width ?? 0).toBeGreaterThan(0)
    expect((box?.x ?? 0) + (box?.width ?? 0)).toBeLessThanOrEqual(viewport.width + 1)
    await expect(target.getByRole('button', { name: 'Series actions' })).toBeEnabled()
    expect(patches).toBe(1)
    expect(offers).toBe(0)

    const timeline = await readTimeline(page)
    expect(timeline.moveAt).not.toBeNull()
    expect(timeline.patchDoneAt).not.toBeNull()
    // No Queue or Roll read after the move: the reply seeded them.
    expect(readsAfterMove(timeline)).toEqual([])
    expect((timeline.settledAt ?? 0) - (timeline.patchDoneAt ?? 0)).toBeLessThanOrEqual(SETTLE_BUDGET_MS)
  })
}
