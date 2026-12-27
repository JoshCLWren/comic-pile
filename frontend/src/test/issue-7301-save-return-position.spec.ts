/**
 * Issue #7301 - saving a rating from a non-zero Rate scroll offset must leave
 * the Roll stage settled on its first visible frame (no smooth corrective
 * scroll), and delayed post-save pool data must not move the die, mosaic or
 * controls afterwards. Desktop and mobile are both covered; reduced motion
 * keeps the instant anchor.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import { installFixtures, VIEWPORTS } from './rollTransitionFixtures'

interface Rect { top: number; left: number; width: number; height: number }
interface RollFrame {
  scrollers: number[]
  die: Rect | null
  stage: Rect | null
  mosaic: Rect | null
  candidates: Rect | null
}

declare global {
  interface Window {
    __rollFirstFrame7301?: RollFrame | null
  }
}

const VIEWPORTS_7301 = VIEWPORTS.filter(
  (viewport) => viewport.name === 'desktop-1440x900' || viewport.name === 'mobile-390x844',
)

const READ_FRAME = () => {
  const scrollers: number[] = []
  let node: HTMLElement | null = document.querySelector('[data-testid="roll-stage"]')
  while (node && node !== document.body) {
    const overflowY = getComputedStyle(node).overflowY
    if (overflowY === 'auto' || overflowY === 'scroll') scrollers.push(Math.round(node.scrollTop))
    node = node.parentElement
  }
  const rect = (selector: string) => {
    const element = document.querySelector(selector)
    if (!element) return null
    const box = element.getBoundingClientRect()
    return { top: Math.round(box.top), left: Math.round(box.left), width: Math.round(box.width), height: Math.round(box.height) }
  }
  return {
    scrollers,
    die: rect('[data-testid="main-die-3d"]'),
    stage: rect('[data-testid="roll-stage"]'),
    mosaic: rect('[data-testid="creator-showcase-wall"]'),
    candidates: rect('[data-testid="roll-candidates-trigger"]'),
  }
}

const RECORD_FIRST_ROLL_FRAME = () => {
  window.__rollFirstFrame7301 = null
  let sawRate = document.querySelector('.roll-rate-stage') != null
  const read = () => {
    const scrollers: number[] = []
    let node: HTMLElement | null = document.querySelector('[data-testid="roll-stage"]')
    while (node && node !== document.body) {
      const overflowY = getComputedStyle(node).overflowY
      if (overflowY === 'auto' || overflowY === 'scroll') scrollers.push(Math.round(node.scrollTop))
      node = node.parentElement
    }
    const rect = (selector: string) => {
      const element = document.querySelector(selector)
      if (!element) return null
      const box = element.getBoundingClientRect()
      return { top: Math.round(box.top), left: Math.round(box.left), width: Math.round(box.width), height: Math.round(box.height) }
    }
    return {
      scrollers,
      die: rect('[data-testid="main-die-3d"]'),
      stage: rect('[data-testid="roll-stage"]'),
      mosaic: rect('[data-testid="creator-showcase-wall"]'),
      candidates: rect('[data-testid="roll-candidates-trigger"]'),
    }
  }
  const tick = () => {
    if (document.querySelector('.roll-rate-stage') != null) { sawRate = true; requestAnimationFrame(tick); return }
    if (!sawRate) { requestAnimationFrame(tick); return }
    window.__rollFirstFrame7301 = read()
  }
  requestAnimationFrame(tick)
}

async function readFrame(page: Page): Promise<RollFrame> {
  return page.evaluate(READ_FRAME)
}

async function recordFirstRollFrame(page: Page): Promise<void> {
  await page.evaluate(RECORD_FIRST_ROLL_FRAME)
}

/**
 * Hold the real post-save Roll pool read. The committed rating adds the
 * low-rated series to the browser snooze cookie, so once Rate closes Roll
 * reads eligible-issue-ids with `snoozed=3` (19 remaining series) and then
 * requests that 19-issue `/issues/cards` batch. The pre-close refetch and its
 * 20-issue cards batch resolve normally so Rate can close; the post-close
 * cards read stays pending until after the first Roll frame is inspected.
 */
async function installPostClosePoolHold(page: Page) {
  let releasePool: () => void = () => undefined
  const poolGate = new Promise<void>((resolve) => { releasePool = resolve })
  const heldPoolReads: string[] = []
  let heldCardIssueIds: number[] = []
  let resolvedPoolReads = 0

  await page.route('**/api/v2/threads:batchGet', (route) =>
    route.fulfill({ json: { threads: [] } }),
  )
  await page.route(/\/api\/v2\/roll\/eligible-issue-ids(?:\?|$)/, async (route) => {
    const url = new URL(route.request().url())
    const snoozed = (url.searchParams.get('snoozed') ?? '').split(',').filter(Boolean)
    if (snoozed.includes('3')) {
      return route.fulfill({ json: {
        die: 20,
        thread_ids: Array.from({ length: 20 }, (_, index) => index + 1)
          .filter((id) => id !== 3),
        issue_ids: Array.from({ length: 20 }, (_, index) => (index + 1) * 10)
          .filter((id) => id !== 30),
        pool_reason: 'ready',
      } })
    }
    return route.fallback()
  })
  await page.route(/\/api\/v2\/issues\/cards(?:\?|$)/, async (route) => {
    // SAFETY: this route only receives the bounded Roll card batch body.
    const body = route.request().postDataJSON() as { issue_ids?: number[] }
    const issueIds = body.issue_ids ?? []
    if (issueIds.length > 0 && !issueIds.includes(30)) {
      heldPoolReads.push('/api/v2/issues/cards')
      heldCardIssueIds = issueIds
      await poolGate
      resolvedPoolReads += 1
    }
    return route.fallback()
  })

  return {
    heldPoolReads,
    heldCardIssueIds: () => heldCardIssueIds,
    releasePool,
    resolvedPoolReads: () => resolvedPoolReads,
  }
}

/**
 * #7541 unified the two optional Rate cards into one compact Reading order
 * section. With the empty transition fixture the whole Rate workspace now fits
 * inside the bounded desktop scroller at 1440x900, so #7301 has no non-zero
 * offset to return from and the first-frame assertion would be vacuous.
 * Populate that same section with representative blocked reading-order detail
 * (real rendered text, no manufactured height) so the canonical desktop
 * viewport genuinely overflows again. The viewport, the save path and the
 * assertions stay unchanged.
 */
async function installPopulatedReadingOrder(page: Page) {
  await page.route(/\/api\/v2\/issues\/\d+\/reader-context(?:\?|$)/, (route) =>
    route.fulfill({ json: {
      issue_id: 30,
      series: {
        identity_source: 'comicvine',
        series_name: 'Roll Motion Comic 3',
        ratings_count: 0,
        average_rating: null,
        highest_rating: null,
        lowest_rating: null,
        previous_issue: null,
        recent_ratings: [],
      },
      crossovers: [],
      local_chain: { issues: [], edges: [] },
    } }),
  )
  await page.route(/\/api\/v2\/threads\/\d+\/readingOrders(?:\?|$)/, (route) =>
    route.fulfill({ json: {
      reading_orders: [
        { id: 7, name: 'Cosmic Marvel', description: null, total_items: 12, completed_items: 5, items: [] },
        { id: 8, name: 'Saturday morning cartoons', description: null, total_items: 9, completed_items: 2, items: [] },
        { id: 9, name: 'Reading before bed', description: null, total_items: 31, completed_items: 30, items: [] },
        { id: 10, name: 'Hugo nominations', description: null, total_items: 4, completed_items: 0, items: [] },
      ],
    } }),
  )
  await page.route(/\/api\/v2\/threads\/\d+\/connections(?:\?|$)/, (route) =>
    route.fulfill({ json: {
      thread_id: 3,
      connected_threads: [
        { thread_id: 21, title: 'Roll Motion Comic 21', connection_type: 'prerequisite', dependency_id: 101, issue_number: '4', is_circular: false },
        { thread_id: 22, title: 'Roll Motion Comic 22', connection_type: 'sequel', dependency_id: 102, issue_number: '1', is_circular: false },
        { thread_id: 23, title: 'Roll Motion Comic 23', connection_type: 'crossover', dependency_id: 103, issue_number: '2', is_circular: false },
        { thread_id: 24, title: 'Roll Motion Comic 24', connection_type: 'spin-off', dependency_id: 104, issue_number: null, is_circular: false },
        { thread_id: 25, title: 'Roll Motion Comic 25', connection_type: 'prerequisite', dependency_id: 105, issue_number: '7', is_circular: true },
      ],
    } }),
  )
  await page.route(/\/api\/v2\/reading-boundaries(?:\?|$)/, async (route) => {
    // SAFETY: this route only receives the bounded batch body from the boundaries client.
    const body = route.request().postDataJSON() as { thread_ids?: number[] }
    const boundaryIssue = (threadId: number, issueId: number, issueNumber: string) => ({
      issue_id: issueId,
      thread_id: threadId,
      thread_title: 'Roll Motion Comic 3',
      issue_number: issueNumber,
      label: `Roll Motion Comic 3 #${issueNumber}`,
      reading_lists: [],
      volume_label: null,
    })
    const threads = Object.fromEntries((body.thread_ids ?? []).map((threadId) => [threadId, {
      thread_id: threadId,
      state: 'blocked',
      summary: 'This comic is waiting on earlier reading.',
      blockers: [
        { kind: 'strict_order', origin: 'reading_list', reason: 'Read the previous issue in this reading order first.', waiting_on: [boundaryIssue(threadId, 30, '1')], editor: { kind: 'reading_list', label: 'reading order', list_id: 7 } },
        { kind: 'prerequisite', origin: 'reader_prerequisite', reason: 'The prerequisite comic is still unread.', waiting_on: [boundaryIssue(threadId, 31, '2')], editor: { kind: 'prerequisite', label: 'prerequisites', thread_id: threadId } },
        { kind: 'hold', origin: 'reading_list', reason: 'This reading order is on hold until its next issue lands.', waiting_on: [boundaryIssue(threadId, 32, '3')], editor: { kind: 'reading_list', label: 'reading order', list_id: 8 } },
        { kind: 'after_previous', origin: 'reading_list', reason: 'Finish the issue before this one in the list.', waiting_on: [boundaryIssue(threadId, 33, '4')], editor: { kind: 'reading_list', label: 'reading order', list_id: 9 } },
        { kind: 'reading_cycle', origin: 'reading_list', reason: 'The reading order has a cycle to repair.', waiting_on: [boundaryIssue(threadId, 34, '5')], editor: { kind: 'reading_list', label: 'reading order', list_id: 10 } },
        { kind: 'release_date', origin: 'publication', reason: 'The next issue is not on sale yet.', release_date: '2027-01-06', waiting_on: [boundaryIssue(threadId, 35, '6')], editor: null },
      ],
    }]))
    await route.fulfill({ json: { evaluator: 'enabled', threads } })
  })
}

/** Open the unified Reading order section and wait for its populated detail to lay out. */
async function openReadingOrder(page: Page): Promise<void> {
  await page.getByRole('button', { name: 'Reading order' }).click()
  await expect(page.getByRole('list', { name: 'Active reading blockers' })).toBeVisible()
}

/** Move every scrollable Rate ancestor away from the top, and report them. */
async function scrollRateWorkspace(page: Page): Promise<number[]> {
  return page.evaluate(() => {
    const touched: number[] = []
    let node: HTMLElement | null = document.querySelector('[data-testid="save-and-continue"]')
    while (node && node !== document.body) {
      const overflowY = getComputedStyle(node).overflowY
      const max = node.scrollHeight - node.clientHeight
      if ((overflowY === 'auto' || overflowY === 'scroll') && max > 1) {
        node.scrollTop = Math.min(320, max)
        touched.push(Math.round(node.scrollTop))
      }
      node = node.parentElement
    }
    return touched
  })
}

function expectSameTops(first: RollFrame, settled: RollFrame, label: string): void {
  for (const key of ['die', 'stage', 'mosaic', 'candidates'] as const) {
    expect(first[key], `${label}: ${key} present on the first frame`).not.toBeNull()
    expect(settled[key], `${label}: ${key} present when settled`).not.toBeNull()
    expect(Math.abs(first[key]!.top - settled[key]!.top), `${label}: ${key} top moved`).toBeLessThanOrEqual(2)
    expect(Math.abs(first[key]!.left - settled[key]!.left), `${label}: ${key} left moved`).toBeLessThanOrEqual(2)
  }
  expect(first.scrollers, `${label}: scroll offsets changed`).toEqual(settled.scrollers)
}

function expectFirstFrameInViewport(
  frame: RollFrame,
  viewport: { width: number; height: number },
  label: string,
): void {
  for (const key of ['die', 'stage', 'mosaic', 'candidates'] as const) {
    const rect = frame[key]
    expect(rect, `${label}: ${key} rendered on the first frame`).not.toBeNull()
    expect(rect!.top, `${label}: ${key} top inside viewport`).toBeGreaterThanOrEqual(-1)
    expect(rect!.left, `${label}: ${key} left inside viewport`).toBeGreaterThanOrEqual(-1)
    expect(rect!.top + rect!.height, `${label}: ${key} bottom inside viewport`).toBeLessThanOrEqual(viewport.height + 1)
    expect(rect!.left + rect!.width, `${label}: ${key} right inside viewport`).toBeLessThanOrEqual(viewport.width + 1)
  }
  expect(frame.scrollers.length, `${label}: a Roll scroller was found`).toBeGreaterThan(0)
  expect(frame.scrollers.some((offset) => offset !== 0), `${label}: scroller offsets are zero`).toBe(false)
}

test.describe('issue #7301: save returns the Roll stage to its settled position', () => {
  for (const viewport of VIEWPORTS_7301) {
    test(`first Roll frame is settled after saving from a scrolled Rate view (${viewport.name})`, async ({ page }) => {
      await installFixtures(page, { die: 20, winner: 3, providerCovers: true })
      await installPopulatedReadingOrder(page)
      const poolHold = await installPostClosePoolHold(page)
      await page.setViewportSize({ width: viewport.width, height: viewport.height })
      await page.goto('/', { waitUntil: 'domcontentloaded' })
      await expect(page.getByTestId('roll-stage')).toBeVisible()
      await page.getByTestId('main-die-3d').click()
      await page.getByRole('button', { name: 'Read it', exact: true }).click()
      await expect(page.getByTestId('save-and-continue')).toBeVisible({ timeout: 15000 })
      // The rating starts at the prediction floor (#7751); step to the old 3.0
      // default so the threshold branch this scroll test was built against
      // still holds.
      await page.locator('#rating-input').press('ArrowLeft')
      await expect(page.getByTestId('save-and-continue')).toBeEnabled()

      // Populated optional Rate detail makes the workspace taller than the
      // viewport so the desktop bounded scroller (and #root on mobile) can
      // hold a real offset.
      await openReadingOrder(page)

      const scrolled = await scrollRateWorkspace(page)
      expect(scrolled.length, 'a Rate scroller moved').toBeGreaterThan(0)
      expect(scrolled.some((offset) => offset > 0), 'the Rate workspace started off the top').toBe(true)

      await recordFirstRollFrame(page)

      // Dispatch without Playwright's auto-scroll normalization so the Rate
      // offset survives to the save.
      await page.getByTestId('save-and-continue').dispatchEvent('click')
      await page.waitForFunction(() => window.__rollFirstFrame7301 != null, undefined, { timeout: 15000 })
      const first = await page.evaluate(() => window.__rollFirstFrame7301!)

      // The post-close pool read is still pending, Rate is already closed and
      // the first Roll frame is settled in the viewport.
      await expect(page.locator('.roll-rate-stage')).toHaveCount(0)
      await expect(page.getByTestId('save-and-continue')).toHaveCount(0)
      await expect.poll(() => poolHold.heldPoolReads.length).toBeGreaterThan(0)
      expect(poolHold.heldPoolReads[0]).toContain('/issues/cards')
      expect(poolHold.heldCardIssueIds()).toHaveLength(19)
      expect(poolHold.heldCardIssueIds()).not.toContain(30)
      expect(poolHold.resolvedPoolReads(), 'the held pool read resolved before the first frame').toBe(0)
      expectFirstFrameInViewport(first, viewport, viewport.name)

      // Release the real pool read and wait for it deterministically, then
      // prove the arriving data never moved the stage.
      const delayedResponse = page.waitForResponse((response) => response.url().includes('/api/v2/issues/cards'))
      poolHold.releasePool()
      await delayedResponse
      expect(poolHold.resolvedPoolReads()).toBeGreaterThan(0)
      await expect.poll(async () => (await readFrame(page)).die?.top).toBe(first.die!.top)
      const settled = await readFrame(page)
      expectSameTops(first, settled, viewport.name)
    })
  }

  test('reduced motion keeps the first Roll frame settled after save', async ({ page }) => {
    const viewport = { width: 390, height: 844 }
    await page.emulateMedia({ reducedMotion: 'reduce' })
    await installFixtures(page, { die: 20, winner: 3, providerCovers: true })
    await installPopulatedReadingOrder(page)
    const poolHold = await installPostClosePoolHold(page)
    await page.setViewportSize(viewport)
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await expect(page.getByTestId('roll-stage')).toBeVisible()
    await page.getByTestId('main-die-3d').click()
    await page.getByRole('button', { name: 'Read it', exact: true }).click()
    await expect(page.getByTestId('save-and-continue')).toBeVisible({ timeout: 15000 })
    // The rating starts at the prediction floor (#7751); step to the old 3.0
    // default so the threshold branch this scroll test was built against still
    // holds.
    await page.locator('#rating-input').press('ArrowLeft')
    await expect(page.getByTestId('save-and-continue')).toBeEnabled()

    await openReadingOrder(page)
    const scrolled = await scrollRateWorkspace(page)
    expect(scrolled.length, 'a Rate scroller moved').toBeGreaterThan(0)
    expect(scrolled.some((offset) => offset > 0), 'the Rate workspace started off the top').toBe(true)

    await recordFirstRollFrame(page)
    await page.getByTestId('save-and-continue').dispatchEvent('click')
    await page.waitForFunction(() => window.__rollFirstFrame7301 != null, undefined, { timeout: 15000 })
    const first = await page.evaluate(() => window.__rollFirstFrame7301!)

    await expect(page.locator('.roll-rate-stage')).toHaveCount(0)
    await expect(page.getByTestId('save-and-continue')).toHaveCount(0)
    await expect.poll(() => poolHold.heldPoolReads.length).toBeGreaterThan(0)
    expect(poolHold.heldPoolReads[0]).toContain('/issues/cards')
    expect(poolHold.heldCardIssueIds()).toHaveLength(19)
    expect(poolHold.heldCardIssueIds()).not.toContain(30)
    expect(poolHold.resolvedPoolReads(), 'the held pool read resolved before the first frame').toBe(0)
    expectFirstFrameInViewport(first, viewport, 'reduced-motion')

    const delayedResponse = page.waitForResponse((response) => response.url().includes('/api/v2/issues/cards'))
    poolHold.releasePool()
    await delayedResponse
    expect(poolHold.resolvedPoolReads()).toBeGreaterThan(0)
    await expect.poll(async () => (await readFrame(page)).die?.top).toBe(first.die!.top)
    const settled = await readFrame(page)
    expectSameTops(first, settled, 'reduced-motion')
  })
})
