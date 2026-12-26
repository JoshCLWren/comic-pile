/**
 * #7513 browser audit: a snoozing Roll Again updates the Roll page from the
 * offer reply alone.
 *
 * The real app opens on deterministic fixtures and rolls once. Roll Again then
 * passes the offered series, and its offer is held for 2 s. The reply carries
 * the die state and eligible pool the write committed. The page must show the
 * new comic and the new die, and it must send no die-state or eligible-pool
 * read after the tap. Timings come from `performance.now()` inside the page.
 */
import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'
import { openRollPage } from './rollStageFixtures'

const OFFER_DELAY_MS = 2000
/** Design plan: the throw takes about 1 s once the offer answers. */
const THROW_BUDGET_MS = 1500

const VIEWPORTS = [
  { name: 'phone-390x844', width: 390, height: 844 },
  { name: 'desktop-1440x900', width: 1440, height: 900 },
] as const

const FIRST = { threadId: 1, issueId: 10, title: 'Stage Comic 1', issueNumber: '1', result: 1 }
const NEXT_TITLE = 'Stage Comic 2'
/** Series 2 to 8 stay in play on the d8 after series 1 is passed. */
const NEXT_THREADS = [2, 3, 4, 5, 6, 7, 8]

/** The Roll Again reply: the next offer plus what the snooze committed. */
const ROLL_AGAIN_REPLY = {
  thread_id: 2, result: 1, title: NEXT_TITLE, issues_remaining: 2, queue_position: 2,
  die_size: 8, offset: 0, snoozed_count: 1, snoozed_thread_id: 1, issue_id: 20,
  issue_number: '1', next_issue_id: null, next_issue_number: null, total_issues: 2,
  reading_progress: null, face_landings: [1], resolving_face: 1, direct_face: 1,
  last_rolled_result: 1, explanation: null, result_view: null,
  die_state: { die: 8, default_die: 6, ladder: [4, 6, 8, 10, 12, 20], last_roll: null },
  eligible_issue_ids: {
    die: 8, pool_version: 2, pool_reason: 'ready', graph_status: 'ok', face_plan: null,
    thread_ids: NEXT_THREADS, issue_ids: NEXT_THREADS.map((thread) => thread * 10),
  },
  pool_version: 2,
  snoozed_thread_ids: [1],
}

interface PageTimeline {
  rerollAt: number | null
  offerDoneAt: number | null
  resultAt: number | null
  requests: { url: string; at: number }[]
}

declare global {
  interface Window {
    /** In-page timeline this audit reads back (#7513). */
    __roll7513?: PageTimeline
  }
}

/** Record every request start, the Roll Again tap, the offer's end and the new result. */
async function installTimeline(page: Page): Promise<void> {
  await page.addInitScript((nextTitle) => {
    const timeline: PageTimeline = { rerollAt: null, offerDoneAt: null, resultAt: null, requests: [] }
    window.__roll7513 = timeline
    const open = XMLHttpRequest.prototype.open
    XMLHttpRequest.prototype.open = function patchedOpen(
      this: XMLHttpRequest,
      ...args: [method: string, url: string | URL, async?: boolean, username?: string | null, password?: string | null]
    ): void {
      const [method, url] = args
      const href = String(url)
      this.addEventListener('loadstart', () => timeline.requests.push({ url: `${method} ${href}`, at: performance.now() }))
      if (href.includes('/roll/offer')) {
        this.addEventListener('loadend', () => {
          if (timeline.rerollAt != null) timeline.offerDoneAt = performance.now()
        })
      }
      open.call(this, method, url, args[2] ?? true, args[3], args[4])
    }
    document.addEventListener('pointerdown', ({ target }) => {
      if (target instanceof Element && target.closest('[data-testid="reroll-offer"]')) {
        timeline.rerollAt ??= performance.now()
      }
    }, { capture: true })
    new MutationObserver(() => {
      if (timeline.rerollAt == null || timeline.resultAt != null) return
      const headings = document.querySelectorAll('[data-testid="roll-rate-stage"] [data-testid="comic-header-title"]')
      if (Array.from(headings).some((heading) => heading.textContent?.includes(nextTitle))) {
        timeline.resultAt = performance.now()
      }
    }).observe(document, { childList: true, subtree: true, characterData: true })
  }, NEXT_TITLE)
}

/** Let the first offer through; hold the Roll Again offer until released. */
async function holdRollAgain(page: Page) {
  let arrived!: () => void
  let release!: () => void
  const requested = new Promise<void>(resolve => { arrived = resolve })
  const released = new Promise<void>(resolve => { release = resolve })
  let offers = 0
  await page.route('**/api/v2/roll/offer', async (route) => {
    if (route.request().method() !== 'POST') return route.fallback()
    offers += 1
    if (offers === 1) return route.fallback()
    arrived()
    await released
    return route.fulfill({ json: ROLL_AGAIN_REPLY })
  })
  return { requested, release }
}

/** The die-state and pool reads that started after the Roll Again tap. */
function readsAfterTap(timeline: PageTimeline): string[] {
  const tapAt = timeline.rerollAt ?? Number.POSITIVE_INFINITY
  return timeline.requests
    .filter((request) => request.at >= tapAt && request.url.startsWith('GET '))
    .map((request) => request.url.replace(/^(\w+) .*?(\/api\/[^?]*).*$/, '$1 $2'))
    .filter((url) => url.endsWith('/roll/die-state') || url.endsWith('/roll/eligible-issue-ids'))
}

async function readTimeline(page: Page): Promise<PageTimeline> {
  const raw = await page.evaluate(() => JSON.stringify(window.__roll7513))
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
  test(`#7513 Roll Again updates the page from its reply at ${viewport.name}`, async ({ page }) => {
    // Start the fake clock at the real time. The snooze cookie expires at
    // the next midnight of the page clock, and a past date drops it at once.
    const startedAt = Date.now()
    await page.clock.install({ time: startedAt })
    await installTimeline(page)
    const rollAgain = await holdRollAgain(page)
    await openRollPage(page, viewport, { value: 6 }, { offers: [FIRST] })
    const die = page.locator('#main-die-3d')
    await expect(die).toBeEnabled({ timeout: 15_000 })
    await die.click()
    const stage = page.getByTestId('roll-rate-stage')
    const heading = stage.getByTestId('comic-header-title').first()
    await expect(heading).toContainText(FIRST.title, { timeout: 15_000 })
    const reroll = stage.getByTestId('reroll-offer')
    await expect(reroll).toBeEnabled()
    await settleFrames(page)

    await page.clock.pauseAt(startedAt + 10 * 60_000)
    try {
      await reroll.click()
      await rollAgain.requested
      await page.clock.runFor(OFFER_DELAY_MS)
      rollAgain.release()
      await expect.poll(() => page.evaluate(() => window.__roll7513?.offerDoneAt ?? null)).not.toBeNull()
      await page.clock.runFor(THROW_BUDGET_MS)
      await expect(heading).toContainText(NEXT_TITLE, { timeout: OFFER_DELAY_MS + 10_000 })
    } finally {
      rollAgain.release()
      await page.clock.fastForward(5_000)
    }
    await settleFrames(page)

    // The new comic is usable and fits the screen.
    await expect(page.getByTestId('read-offer')).toBeEnabled()
    const headingBox = await heading.boundingBox()
    expect(headingBox?.width ?? 0).toBeGreaterThan(0)
    expect((headingBox?.x ?? 0) + (headingBox?.width ?? 0)).toBeLessThanOrEqual(viewport.width + 1)

    const timeline = await readTimeline(page)
    expect(timeline.rerollAt).not.toBeNull()
    expect(timeline.offerDoneAt).not.toBeNull()
    expect(timeline.resultAt).not.toBeNull()
    // No die-state or pool read after the tap: the reply seeded both.
    expect(readsAfterTap(timeline)).toEqual([])
    const rerollAt = timeline.rerollAt ?? 0
    const offerDoneAt = timeline.offerDoneAt ?? 0
    const resultAt = timeline.resultAt ?? 0
    expect(offerDoneAt - rerollAt).toBeGreaterThanOrEqual(OFFER_DELAY_MS - 50)
    expect(resultAt - offerDoneAt).toBeLessThanOrEqual(THROW_BUDGET_MS)
  })
}
