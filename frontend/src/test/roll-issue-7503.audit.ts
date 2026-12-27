/**
 * #7503 browser audit: the predicted rating on the real Roll screen.
 *
 * Issue #7503 rewrites affinity (predicted rating) to a scoped indexed
 * query. This audit proves the screen behavior on the real app with
 * deterministic fixtures, at 390 px and 1440 px (the audit config's two
 * projects): every `POST /api/v2/roll/offer` is held for 2 s, the offered
 * issue is Daredevil #174 (issue 10), and the affinity read answers only
 * after the rating area opens. It checks:
 * - DOM state and clickable controls: the die, the Read it action, the
 *   loading prediction and the seeded rating value stay visible, sized and
 *   clickable at this viewport.
 * - Matching issue IDs: the single affinity read names the offered issue
 *   (10), and the frozen ready estimate 2.9801647983049393 lands as
 *   `3.0 / 5` with `1349 matching rated comics`, never the default.
 * - In-page timings (`performance.now()` recorded in the page): the offer
 *   observes the injected 2 s delay, no affinity read starts while the roll
 *   is pending, and the prediction is requested only after the offer settles.
 *
 * Timing numbers are recorded on the attachment, never asserted against
 * wall-clock waits, so the audit stays deterministic on a busy CI runner.
 */
import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'
import { gateRollOffers } from './gatedRollOffers'
import { FIXTURE_COVER_URL, openRollPage } from './rollStageFixtures'

const OFFER_DELAY_MS = 2000
/** The offer the shared fixtures answer carries issue_id 10. */
const FIXTURE_ISSUE_ID = 10
const AFFINITY_PATH = `/api/v2/issues/${FIXTURE_ISSUE_ID}/affinity`
/** The frozen full-history estimate pinned by tests/affinity_full_fixture.rs. */
const FROZEN_ESTIMATE = 2.9801647983049393

const METADATA = {
  comicvine_issue_id: '21508',
  comicvine_url: null,
  series_name: 'Daredevil',
  series_id: 1,
  issue_number: '174',
  name: 'The Glass City',
  description: null,
  image_url: null,
  cover_date: '1981-09-01',
  store_date: null,
  story_arcs: [],
  creators: [
    { name: 'Frank Miller', roles: ['writer'] },
    { name: 'Klaus Janson', roles: ['penciller'] },
  ],
}

/** A ready prediction with the frozen full-history evidence counts. */
const AFFINITY = {
  issue_id: FIXTURE_ISSUE_ID,
  status: 'ready',
  estimate: FROZEN_ESTIMATE,
  personal_mean: 3.4107248960190137,
  model: 'semantic_mean_equal',
  single_namespace: null,
  history_rows: 3366,
  ignored_rows: 0,
  matching_evidence_issues: 1349,
  known_feature_count: 18,
  target_feature_count: 18,
  coverage: 1,
  matched_display_labels: [],
  coefficients: [],
  contributions: [
    { namespace: 'character', stable_id: '9001', display_label: 'Wolverine', effect: 0.1, coefficient: 1, contribution: 0.1, sample_size: 40, shrinkage: 1 },
    { namespace: 'team', stable_id: '9002', display_label: 'X-Men', effect: 0.02, coefficient: 1, contribution: 0.02, sample_size: 40, shrinkage: 1 },
    { namespace: 'custom', stable_id: 'x-men', display_label: 'x-men', effect: 0.05, coefficient: 1, contribution: 0.05, sample_size: 40, shrinkage: 1 },
  ],
  feature_groups: [],
}

interface AffinityRequestStart {
  at: number
  path: string
}

interface PageTimeline {
  tapAt: number | null
  offerStartAt: number | null
  offerDoneAt: number | null
  affinityStarts: AffinityRequestStart[]
  affinityDoneAt: number | null
}

declare global {
  interface Window {
    /** In-page timeline this audit reads back (#7503). */
    __roll7503?: PageTimeline
  }
}

/** Record the tap, offer and affinity request timeline in the page clock. */
async function installTimeline(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const timeline: PageTimeline = {
      tapAt: null,
      offerStartAt: null,
      offerDoneAt: null,
      affinityStarts: [],
      affinityDoneAt: null,
    }
    window.__roll7503 = timeline
    const now = () => performance.now()
    const pathOf = (url: string): string => {
      try {
        return new URL(url, location.href).pathname
      } catch {
        return url
      }
    }
    const isOffer = (path: string) => path === '/api/v2/roll/offer'
    const isAffinity = (path: string) => /^\/api\/v2\/issues\/\d+\/affinity\/?$/.test(path)
    const recordStart = (url: string) => {
      const path = pathOf(url)
      if (isOffer(path)) timeline.offerStartAt = now()
      if (isAffinity(path)) timeline.affinityStarts.push({ at: now(), path })
    }
    const recordDone = (url: string) => {
      const path = pathOf(url)
      if (isOffer(path)) timeline.offerDoneAt = now()
      if (isAffinity(path)) timeline.affinityDoneAt = now()
    }
    const originalFetch = window.fetch
    window.fetch = function patchedFetch(this: WindowOrWorkerGlobalScope, input, init) {
      const url = input instanceof Request ? input.url : String(input)
      recordStart(url)
      const result = originalFetch.call(this, input, init)
      void result.then(
        () => recordDone(url),
        () => recordDone(url),
      )
      return result
    }
    const originalOpen = XMLHttpRequest.prototype.open
    XMLHttpRequest.prototype.open = function patchedOpen(
      this: XMLHttpRequest,
      ...args: [method: string, url: string | URL, async?: boolean, username?: string | null, password?: string | null]
    ): void {
      const [method, url] = args
      const href = String(url)
      this.addEventListener('loadstart', () => recordStart(href), { once: true })
      this.addEventListener('loadend', () => recordDone(href), { once: true })
      originalOpen.call(this, method, url, args[2] ?? true, args[3], args[4])
    }
    const markTap = () => { timeline.tapAt ??= now() }
    document.addEventListener('pointerdown', markTap, { capture: true })
    document.addEventListener('click', markTap, { capture: true })
  })
}

test('#7503 predicted rating names the offered issue and stays usable at this viewport', async ({ page }, info) => {
  const viewport = page.viewportSize()
  if (!viewport) throw new Error('Audit requires a viewport')

  await page.clock.install()
  await installTimeline(page)
  await openRollPage(page, viewport, { value: 6 }, {
    coverUrl: FIXTURE_COVER_URL,
    offers: [{
      threadId: 1, issueId: FIXTURE_ISSUE_ID, title: 'Daredevil', issueNumber: '174', result: 1,
      explanation: 'Daredevil #174 is next in your queue.',
    }],
    identityByIssue: {
      [FIXTURE_ISSUE_ID]: { threadId: 1, title: 'Daredevil', comicVineIssueId: '21508' },
    },
  })
  // The test holds the offer and moves the fake page clock 2 s.
  const offers = await gateRollOffers(page)
  await page.route(`**/api/v2/issues/${FIXTURE_ISSUE_ID}/comicvine**`, route =>
    route.fulfill({ json: METADATA }))

  let releaseAffinity!: () => void
  const affinityGate = new Promise<void>((resolve) => { releaseAffinity = resolve })
  const affinityRequests: string[] = []
  await page.route(`**/api/v2/issues/${FIXTURE_ISSUE_ID}/affinity**`, async (route) => {
    affinityRequests.push(new URL(route.request().url()).pathname)
    await affinityGate
    return route.fulfill({ json: AFFINITY })
  })

  // The die is visible, sized and clickable before the roll.
  const die = page.getByTestId('main-die-3d')
  const dieModel = die.locator('.dice-3d')
  await expect(die).toBeEnabled({ timeout: 15_000 })
  // The 3D faces can still settle after the button is enabled; clicking before
  // the idle model is stable makes Playwright fail the actionability check on a
  // slow phone viewport (main Rendered UI Audit race).
  await expect(dieModel).toHaveAttribute('data-motion', 'idle', { timeout: 15_000 })
  await expect(dieModel.locator('img[data-die-face="1"][data-state="loaded"]')).toHaveCount(1, { timeout: 15_000 })
  const dieBox = await die.boundingBox()
  expect(dieBox).not.toBeNull()
  expect(dieBox!.width).toBeGreaterThan(40)
  expect(dieBox!.height).toBeGreaterThan(40)
  expect(dieBox!.x).toBeGreaterThanOrEqual(-1)
  expect(dieBox!.x + dieBox!.width).toBeLessThanOrEqual(viewport.width + 1)

  const offer = page.getByRole('region', { name: 'Your next comic' })
  const readIt = offer.getByRole('button', { name: 'Read it' })
  const offerResponse = page.waitForResponse(
    (res) => res.url().endsWith('/api/v2/roll/offer') && res.request().method() === 'POST',
  )
  try {
    // Use a real pointer at the measured button center. A synthetic click skips
    // pointerdown (the tap timestamp) and can activate an obscured control.
    const x = dieBox!.x + dieBox!.width / 2
    const y = dieBox!.y + dieBox!.height / 2
    expect(await die.evaluate((button, point) =>
      button.contains(document.elementFromPoint(point.x, point.y)), { x, y })).toBe(true)
    await page.mouse.click(x, y)
    await offers[0].requested
    await page.clock.fastForward(OFFER_DELAY_MS)
    await expect(readIt).toHaveCount(0)
    expect(affinityRequests).toEqual([])
  } finally {
    offers[0].release()
  }
  expect((await offerResponse).ok()).toBe(true)
  // The response can arrive after this turn; let its landing animation finish on
  // real timers after the response is in hand. Resuming earlier jumps the paused
  // fake clock to wall-clock time and can strand the landing (#7515).
  await page.clock.resume()

  // The offer arrives after the held 2 s with the matching issue.
  await expect(readIt).toBeVisible({ timeout: OFFER_DELAY_MS + 20_000 })
  await expect(offer.getByTestId('comic-header-title')).toContainText('Daredevil')
  await expect(readIt).toBeEnabled()
  const readItBox = await readIt.boundingBox()
  expect(readItBox).not.toBeNull()
  expect(readItBox!.width).toBeGreaterThan(40)
  expect(readItBox!.height).toBeGreaterThan(30)
  expect(readItBox!.x).toBeGreaterThanOrEqual(-1)
  expect(readItBox!.x + readItBox!.width).toBeLessThanOrEqual(viewport.width + 1)

  // The prediction is idle while the roll is pending: the offer observes the
  // injected delay, and the single affinity read starts only after the offer
  // settles and names the offered issue exactly.
  await expect.poll(() => affinityRequests).toEqual([AFFINITY_PATH])
  const beforeRating = await page.evaluate(() => window.__roll7503 ?? null)
  expect(beforeRating).not.toBeNull()
  expect(beforeRating!.tapAt).not.toBeNull()
  expect(beforeRating!.offerDoneAt).not.toBeNull()
  expect((beforeRating!.offerDoneAt ?? 0) - (beforeRating!.tapAt ?? 0)).toBeGreaterThanOrEqual(OFFER_DELAY_MS - 50)
  expect(beforeRating!.affinityStarts).toHaveLength(1)
  expect(beforeRating!.affinityStarts[0].path).toBe(AFFINITY_PATH)
  expect(beforeRating!.affinityStarts[0].at).toBeGreaterThanOrEqual(beforeRating!.offerDoneAt ?? Number.POSITIVE_INFINITY)

  await readIt.click()

  // The prediction holds its slot while the exact-issue read is held.
  const affinity = page.getByTestId('issue-affinity-panel')
  await expect(affinity).toContainText('Loading…')
  await expect(page.getByTestId('issue-affinity-skeleton')).toBeVisible()
  const loadingBox = await affinity.boundingBox()
  expect(loadingBox).not.toBeNull()
  expect(loadingBox!.width).toBeGreaterThan(0)
  expect(loadingBox!.height).toBeGreaterThan(0)

  // The frozen estimate lands as the ready prediction, not the fallback.
  releaseAffinity()
  await expect(affinity).toContainText('3.0 / 5', { timeout: 15_000 })
  await expect(affinity).toContainText('1349 matching rated comics')
  await expect(affinity).toContainText('your average 3.5')
  await expect(page.getByTestId('issue-affinity-skeleton')).toHaveCount(0)
  await expect(affinity).not.toContainText('Default estimate')

  // The pristine rating starts at the prediction and Save stays usable.
  await expect(page.locator('#rating-value')).toHaveText('3.0')
  const save = page.getByTestId('save-and-continue')
  await expect(save).toBeVisible()
  await expect(save).toBeEnabled()
  const saveBox = await save.boundingBox()
  expect(saveBox).not.toBeNull()
  expect(saveBox!.width).toBeGreaterThan(40)
  expect(saveBox!.height).toBeGreaterThan(30)
  expect(saveBox!.x).toBeGreaterThanOrEqual(-1)
  expect(saveBox!.x + saveBox!.width).toBeLessThanOrEqual(viewport.width + 1)

  const loadedBox = await affinity.boundingBox()
  expect(loadedBox).not.toBeNull()
  expect(loadedBox!.width).toBeGreaterThan(0)
  expect(loadedBox!.height).toBeGreaterThan(0)
  expect(loadedBox!.x).toBeGreaterThanOrEqual(-1)
  expect(loadedBox!.x + loadedBox!.width).toBeLessThanOrEqual(viewport.width + 1)

  const timeline = await page.evaluate(() => window.__roll7503 ?? null)
  expect(timeline).not.toBeNull()
  expect(timeline!.affinityDoneAt).not.toBeNull()
  expect(timeline!.affinityDoneAt ?? 0).toBeGreaterThanOrEqual(timeline!.affinityStarts[0].at)

  await info.attach('roll7503-measurements.json', {
    body: JSON.stringify({
      viewport,
      issueId: FIXTURE_ISSUE_ID,
      estimate: FROZEN_ESTIMATE,
      affinityRequest: AFFINITY_PATH,
      dieBox,
      readItBox,
      loadingBox,
      loadedBox,
      saveBox,
      timeline,
    }, null, 2),
    contentType: 'application/json',
  })
})
