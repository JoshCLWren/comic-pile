/**
 * #7511 browser audit: the Roll result screen renders from the offer alone.
 *
 * The real app opens on deterministic fixtures. After the page loads, every
 * API route except `POST /api/v2/roll/offer` hangs, and the offer itself is
 * held for 2 s. The result screen must still show the title, story title,
 * cover, credits, tags and reason, and the page must send exactly one request
 * between the tap and the result. Timings come from `performance.now()` inside
 * the page, never from Playwright waits.
 */
import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'
import { FIXTURE_COVER_URL, openRollPage } from './rollStageFixtures'

const OFFER_DELAY_MS = 2000
/** Design plan: the throw takes about 1 s once the offer answers. */
const THROW_BUDGET_MS = 1500

const VIEWPORTS = [
  { name: 'phone-390x844', width: 390, height: 844 },
  { name: 'desktop-1440x900', width: 1440, height: 900 },
] as const

const RESULT_VIEW = {
  series_title: 'Stage Comic 1',
  issue_number: '1',
  story_title: 'The Offer Alone',
  cover_url: FIXTURE_COVER_URL,
  cover_date: '2012-08-01',
  credits: [{ name: 'Fiona Staples', role: 'artist' }, { name: 'Brian K. Vaughan', role: 'writer' }],
  tags: { characters: ['Alana'], teams: ['The Will'], other: ['space opera'] },
  reason: 'Stage Comic 1 is next in your queue.',
}

interface PageTimeline {
  tapAt: number | null
  resultAt: number | null
  offerDoneAt: number | null
  requests: { url: string; at: number }[]
}

declare global {
  interface Window {
    /** In-page timeline this audit reads back (#7511). */
    __roll7511?: PageTimeline
  }
}

/** Record every request start, the offer's end, the tap and the result. */
async function installTimeline(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const timeline: PageTimeline = { tapAt: null, resultAt: null, offerDoneAt: null, requests: [] }
    window.__roll7511 = timeline
    const open = XMLHttpRequest.prototype.open
    XMLHttpRequest.prototype.open = function patchedOpen(
      this: XMLHttpRequest,
      ...args: [method: string, url: string | URL, async?: boolean, username?: string | null, password?: string | null]
    ): void {
      const [method, url] = args
      const href = String(url)
      this.addEventListener('loadstart', () => timeline.requests.push({ url: `${method} ${href}`, at: performance.now() }))
      if (href.includes('/roll/offer')) {
        this.addEventListener('loadend', () => { timeline.offerDoneAt = performance.now() })
      }
      open.call(this, method, url, args[2] ?? true, args[3], args[4])
    }
    document.addEventListener('pointerdown', () => { timeline.tapAt ??= performance.now() }, { capture: true })
    new MutationObserver(() => {
      if (timeline.resultAt == null && document.querySelector('[data-testid="roll-result-reason"]')) {
        timeline.resultAt = performance.now()
      }
    }).observe(document, { childList: true, subtree: true })
  })
}

/** Hold the offer for 2 s with a result view, and hang every other route once `hang.on` is set. */
async function installOfferOnlyNetwork(page: Page, hang: { on: boolean }) {
  let arrived!: () => void
  let release!: () => void
  const requested = new Promise<void>(resolve => { arrived = resolve })
  const released = new Promise<void>(resolve => { release = resolve })
  await page.route('**/api/**', async (route) => {
    const path = new URL(route.request().url()).pathname
    if (path.endsWith('/roll/offer')) {
      arrived()
      await released
      return route.fulfill({ json: {
        thread_id: 1, result: 1, title: 'Stage Comic 1', issues_remaining: 2, queue_position: 1,
        die_size: 6, offset: 0, snoozed_count: 0, snoozed_thread_id: null, issue_id: 10,
        issue_number: '1', next_issue_id: null, next_issue_number: null, total_issues: 2,
        reading_progress: null, face_landings: [1], resolving_face: 1, direct_face: 1,
        last_rolled_result: 1, explanation: RESULT_VIEW.reason, result_view: RESULT_VIEW,
      } })
    }
    // A hung route never answers. The result must not wait for it.
    if (hang.on) return
    return route.fallback()
  })
  return { requested, release }
}

for (const viewport of VIEWPORTS) {
  test(`#7511 result renders from the offer alone at ${viewport.name}`, async ({ page }) => {
    await page.clock.install({ time: new Date('2026-01-01T00:00:00Z') })
    const hang = { on: false }
    await installTimeline(page)
    const offer = await installOfferOnlyNetwork(page, hang)
    await openRollPage(page, viewport)
    // The die enables only after the pool reads answer, so hang the other
    // routes only once it is ready to roll.
    const die = page.locator('#main-die-3d')
    await expect(die).toBeEnabled({ timeout: 15_000 })
    // Freeze browser time at a fixed instant: runner scheduling does not
    // count toward either the mock response hold or the animation budget.
    await page.clock.pauseAt(new Date('2026-01-01T00:10:00Z'))
    hang.on = true
    const reason = page.getByTestId('roll-result-reason')
    try {
      await die.click()
      await offer.requested
      await page.clock.fastForward(OFFER_DELAY_MS)
      await expect(reason).toHaveCount(0)
      offer.release()
      // Only advance the animation clock once the actual XHR has answered.
      await expect.poll(() => page.evaluate(() => window.__roll7511?.offerDoneAt ?? null)).not.toBeNull()
      await page.clock.runFor(THROW_BUDGET_MS)
      await expect(reason).toBeVisible({ timeout: OFFER_DELAY_MS + 10_000 })
    } finally {
      offer.release()
      // Resume so post-response timers/RAF fire when the real fallback response arrives.
      await page.clock.resume()
    }
    await expect(reason).toHaveText(RESULT_VIEW.reason)
    await expect(page.getByTestId('comic-header-title').first()).toContainText('Stage Comic 1')
    await expect(page.getByTestId('comic-story-title').first()).toHaveText(RESULT_VIEW.story_title)
    const credits = page.getByTestId('roll-result-credits')
    await expect(credits).toContainText('Fiona Staples')
    await expect(credits).toContainText('Brian K. Vaughan')
    await expect(credits.locator('time')).toHaveAttribute('datetime', RESULT_VIEW.cover_date)
    const tags = page.getByTestId('roll-result-tags')
    for (const tag of ['Alana', 'The Will', 'space opera']) await expect(tags).toContainText(tag)
    const cover = page.locator(`img[src="${FIXTURE_COVER_URL}"]`).first()
    await expect(cover).toBeVisible()

    // Sizes on the real screen: the cover and the reason have area and fit the viewport.
    const coverBox = await cover.boundingBox()
    expect(coverBox?.width ?? 0).toBeGreaterThan(40)
    expect(coverBox?.height ?? 0).toBeGreaterThan(40)
    const reasonBox = await reason.boundingBox()
    expect(reasonBox?.width ?? 0).toBeGreaterThan(0)
    expect((reasonBox?.x ?? 0) + (reasonBox?.width ?? 0)).toBeLessThanOrEqual(viewport.width + 1)
    // The rating control is usable while every other read still hangs.
    await expect(page.locator('#rating-input')).toHaveCount(0)
    await page.getByRole('button', { name: 'Read it' }).click()
    await expect(page.locator('#rating-input')).toBeEnabled()

    const raw = await page.evaluate(() => JSON.stringify(window.__roll7511))
    const timeline: PageTimeline = JSON.parse(raw)
    expect(timeline.tapAt).not.toBeNull()
    expect(timeline.resultAt).not.toBeNull()
    expect(timeline.offerDoneAt).not.toBeNull()
    const tapAt = timeline.tapAt ?? 0
    const resultAt = timeline.resultAt ?? 0
    const offerDoneAt = timeline.offerDoneAt ?? 0
    // Exactly one request between the tap and the rendered result.
    const between = timeline.requests.filter((request) => request.at >= tapAt && request.at <= resultAt)
    const requestNames = between
      .map((request) => request.url.replace(/^(\w+) .*?(\/api\/.*?)(\?.*)?$/, '$1 $2'))
      // Decorative ambient covers are not needed to render the result (#7511).
      .filter((url) => !url.endsWith('/ambientCovers'))
    expect(requestNames).toEqual([
      'POST /api/v2/roll/offer',
    ])
    // The offer was held for 2 s, and the result followed it within the throw budget.
    expect(offerDoneAt - tapAt).toBeGreaterThanOrEqual(OFFER_DELAY_MS - 50)
    expect(resultAt - offerDoneAt).toBeLessThanOrEqual(THROW_BUDGET_MS)
  })
}
