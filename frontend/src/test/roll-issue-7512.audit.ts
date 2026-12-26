/**
 * #7512 browser audit: rating save on the Roll page writes the response into
 * the cache and keeps the screen usable without follow-up GETs for die-state
 * or issue cards. The pool version rises in a real save, so the one pool GET
 * that follows is allowed and expected.
 *
 * Runs at phone and desktop widths on deterministic fixtures. The test holds
 * the offer and moves the fake page clock 2 s, element sizes and clickability
 * are read from the real DOM, and timings come from `performance.now()` inside
 * the page.
 */
import { expect, test } from './fixtures'
import { gateRollOffers } from './gatedRollOffers'
import { installFixtures } from './rollStageFixtures'
import { waitForQuietState } from './waitForState'

const OFFER_DELAY_MS = 2000
const DIE = 6
const RATED_DIE = 8
const OLD_POOL_VERSION = 76
const POOL_VERSION = 77
const ISSUE_ID = 10
const THREAD_ID = 1
const READ_AT = '2026-12-24T05:00:00Z'

const VIEWPORTS = [
  { name: 'phone-390x844', width: 390, height: 844 },
  { name: 'desktop-1440x900', width: 1440, height: 900 },
] as const

const RATE_RESPONSE = {
  die_after: RATED_DIE,
  die_state: {
    die: RATED_DIE,
    default_die: 6,
    ladder: [2, 4, 6, 8, 10, 12, 20],
    last_roll: null,
  },
  pool_version: POOL_VERSION,
  final_rating: 4,
  issue: {
    issue_id: ISSUE_ID,
    issue_number: '1',
    thread_id: THREAD_ID,
    thread_title: 'Stage Comic 1',
    status: 'read',
    rating: 4,
    read_at: READ_AT,
    has_confirmed_identity: false,
    mapping_state: 'unmapped',
    comicvine_issue_id: null,
    cover_image_url: null,
  },
  last_read: {
    issue_id: ISSUE_ID,
    issue_number: '1',
    thread_id: THREAD_ID,
    thread_title: 'Stage Comic 1',
    read_at: READ_AT,
    cover_url: null,
  },
  rating_event_created: true,
  read_event_created: true,
  replayed: false,
  thread: {
    thread_id: THREAD_ID,
    issues_remaining: 1,
    status: 'active',
    last_rating: 4,
    reading_progress: '50.0%',
    next_unread_issue_id: null,
  },
}

function watchedPath(path: string): boolean {
  return path.endsWith('/roll/die-state')
    || path.endsWith('/roll/eligible-issue-ids')
    || path.endsWith('/issues/cards')
}

for (const viewport of VIEWPORTS) {
  const phone = viewport.width === 390

  test.describe(`#7512 rating cache hydration at ${viewport.name}`, () => {
    test.use({ hasTouch: phone, reducedMotion: phone ? 'reduce' : 'no-preference' })

    test('rates a slow offer and hydrates the cache except for the changed pool', async ({ page }) => {
      await installFixtures(page, { value: DIE }, { eligibleCount: 2 })
      await page.setViewportSize(viewport)

      // A real save starts from an older pool version. Every read before the
      // save serves it; the rating response and the follow-up read serve the
      // new one. Count only the reads that start after the save, because the
      // page can read the pool more than once while it loads and rolls.
      let saving = false
      let eligibleReadsAfterSave = 0
      await page.route('**/api/v2/roll/eligible-issue-ids**', async route => {
        if (saving) eligibleReadsAfterSave += 1
        const current = !saving
        await route.fulfill({
          json: {
            die: current ? DIE : RATED_DIE,
            thread_ids: [1, 2],
            issue_ids: [ISSUE_ID, 20],
            pool_reason: 'ready',
            graph_status: 'ok',
            pool_version: current ? OLD_POOL_VERSION : POOL_VERSION,
          },
        })
      })
      await page.route(`**/api/v2/issues/${ISSUE_ID}`, async route => {
        if (route.request().method() !== 'PATCH') return route.fallback()
        await route.fulfill({ json: RATE_RESPONSE })
      })

      const offers = await gateRollOffers(page)

      await page.clock.install()
      await page.goto('/', { waitUntil: 'domcontentloaded' })
      await expect(page.getByTestId('roll-stage')).toBeVisible()

      const die = page.getByRole('button', { name: `Roll the d${DIE}`, exact: true })
      await expect(die).toBeVisible()
      await expect(die).toBeEnabled()
      const dieBox = await die.boundingBox()
      expect(dieBox?.width ?? 0).toBeGreaterThanOrEqual(44)
      expect(dieBox?.height ?? 0).toBeGreaterThanOrEqual(44)

      // Measure activation to the offered result on the page's own clock.
      await die.evaluate(button => {
        button.addEventListener('click', () => {
          const start = performance.now()
          const observer = new MutationObserver(() => {
            const title = document.querySelector('[data-testid="comic-header-title"]')
            if (!title || title.getBoundingClientRect().height === 0) return
            performance.measure('roll-7512:activation-to-offer', { start, end: performance.now() })
            observer.disconnect()
          })
          observer.observe(document.body, { childList: true, subtree: true, attributes: true })
        }, { capture: true, once: true })
      })

      try {
        if (phone) await die.tap()
        else await die.click()
        await offers[0].requested
        await page.clock.runFor(OFFER_DELAY_MS)
        await expect(die).toHaveAttribute('aria-busy', 'true')
      } finally {
        offers[0].release()
      }

      await expect(page.getByTestId('comic-header-title')).toContainText('Stage Comic 1', {
        timeout: OFFER_DELAY_MS + 15_000,
      })
      const elapsed = await page.evaluate(() =>
        performance.getEntriesByName('roll-7512:activation-to-offer')[0]?.duration,
      )
      expect(elapsed, 'page-measured activation includes the injected 2s offer delay')
        .toBeGreaterThanOrEqual(OFFER_DELAY_MS)
      expect(offers.posts()).toBe(1)

      // Enter the rating stage for the offered issue and check the controls.
      await page.getByRole('button', { name: 'Read it', exact: true }).click()
      await page.locator('#rating-input').press('ArrowRight')
      const save = page.getByTestId('save-and-continue')
      await expect(save).toBeVisible()
      await expect(save).toBeEnabled()
      const saveState = await save.evaluate(element => {
        const rect = element.getBoundingClientRect()
        const hit = document.elementFromPoint(rect.x + rect.width / 2, rect.y + rect.height / 2)
        return {
          width: rect.width,
          height: rect.height,
          clickable: hit != null && (hit === element || element.contains(hit)),
        }
      })
      expect(saveState.width).toBeGreaterThanOrEqual(44)
      expect(saveState.height).toBeGreaterThanOrEqual(44)
      expect(saveState.clickable).toBe(true)

      // Record any scoped read that starts after the save click.
      const followUps: string[] = []
      const patchBodies: { issue_id?: number; rating?: number; status?: string }[] = []
      page.on('request', request => {
        const url = new URL(request.url())
        if (request.method() === 'PATCH' && url.pathname.endsWith(`/issues/${ISSUE_ID}`)) {
          // SAFETY: the direct issue rate PATCH body is a plain object with optional rating/status fields.
          const body = request.postDataJSON() as { rating?: number; status?: string }
          patchBodies.push({
            issue_id: Number(url.pathname.split('/').pop()),
            ...body,
          })
        }
        if (!saving) return
        if (request.method() === 'GET' && watchedPath(url.pathname)) {
          followUps.push(`GET ${url.pathname}`)
        }
        if (request.method() === 'POST' && url.pathname.endsWith('/issues/cards')) {
          followUps.push(`POST ${url.pathname}`)
        }
      })
      const patchResponse = page.waitForResponse(response =>
        response.request().method() === 'PATCH'
        && new URL(response.url()).pathname.endsWith(`/issues/${ISSUE_ID}`))

      await save.evaluate(element => {
        element.addEventListener('click', () => {
          performance.mark('roll-7512:save-click')
        }, { capture: true, once: true })
      })
      saving = true
      if (phone) await save.tap()
      else await save.click()

      const response = await patchResponse
      expect(response.ok()).toBe(true)
      // SAFETY: the fixture PATCH route answers with the rate response object declared above.
      const receipt = await response.json() as { issue?: { issue_id?: number }; die_state?: { die?: number } }
      expect(receipt.issue?.issue_id).toBe(ISSUE_ID)
      expect(receipt.die_state?.die).toBeDefined()
      expect(patchBodies).toHaveLength(1)
      expect(patchBodies[0]?.issue_id).toBe(ISSUE_ID)
      expect(patchBodies[0]?.rating).toBeGreaterThan(0)

      // The changed pool version allows exactly one eligible-pool read.
      // Die-state and issue cards must not read again.
      await expect.poll(() => eligibleReadsAfterSave).toBe(1)
      // Wait for the one allowed pool read, then prove the scoped-read list
      // stays quiet: an extra GET fails the moment it is recorded instead of
      // being noticed after a fixed sleep (#7759 determinism).
      await expect.poll(() => followUps.length).toBe(1)
      await waitForQuietState(
        'only the changed pool read follows the save',
        () => followUps.length,
        500,
      )
      expect(followUps).toEqual(['GET /api/v2/roll/eligible-issue-ids'])

      // The rating workspace closed with the save; the Roll stage stays
      // mounted and the hydrated last-read panel shows the rated issue
      // with its saved rating.
      await expect(page.getByTestId('roll-stage')).toBeVisible()
      await expect(page.getByTestId('roll-rate-stage')).toBeHidden()
      const lastReadPanel = page.getByTestId('last-read-floating-panel')
      await expect(lastReadPanel).toBeVisible()
      await expect(lastReadPanel).toContainText('Stage Comic 1')
      await expect(lastReadPanel).toContainText('Saved rating 4/5')
      // The rated issue's card in the pool reflects the saved read.
      await expect(page.getByTestId(`issue-card-trigger-${ISSUE_ID}`)).toBeVisible()

      const savedAt = await page.evaluate(() => performance.getEntriesByName('roll-7512:save-click')[0]?.startTime)
      expect(savedAt).toBeGreaterThan(0)
      test.info().annotations.push({ type: 'activation-to-offer-ms', description: String(elapsed) })
      test.info().annotations.push({ type: 'follow-up-reads', description: String(followUps.length) })
    })
  })
}
