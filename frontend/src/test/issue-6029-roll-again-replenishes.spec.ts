/**
 * Issue #6029 browser acceptance: the reported d6 Roll Again must commit d8,
 * snooze the passed series and refill the die-sized pool from the next eligible
 * queue ranks. The existing daily-snooze spec pins d20, so it cannot observe
 * the iconic d6 -> d8 step, the ordered replacement faces, or consecutive rung
 * advances. These cases drive the real RollPage, offer client, scoped resource
 * hooks and rendered pool against a fake server that applies the canonical
 * "exclude snoozes before bounding" selector, at desktop and mobile widths.
 */
import { expect, test, type Page, type Request } from '@playwright/test'

const LADDER = [2, 4, 6, 8, 10, 12, 20]
const SERIES_COUNT = 30
const SNOOZE_COOKIE = 'comicpile_roll_snoozes'
const seriesTitle = (id: number) => `Series ${id}`

interface RollState {
  die: number
  pending: number | null
  /** snoozed_thread_ids the browser sent on each POST /v2/roll/offer. */
  offerExclusions: number[][]
}

/** The browser-owned snooze set, read from the same encoded cookie the app uses. */
async function browserSnoozes(request: Request): Promise<number[]> {
  const cookie = (await request.allHeaders()).cookie ?? ''
  const raw = cookie
    .split(';')
    .map((entry) => entry.trim())
    .find((entry) => entry.startsWith(`${SNOOZE_COOKIE}=`))
    ?.slice(SNOOZE_COOKIE.length + 1)
  if (!raw) return []
  try {
    const parsed: unknown = JSON.parse(decodeURIComponent(raw))
    if (!Array.isArray(parsed)) return []
    return parsed.flatMap((id): number[] => {
      // SAFETY: JSON.parse yields untyped elements; Number.isInteger and Number() validate the same element as a positive integer snooze ID.
      return Number.isInteger(id) && Number(id) > 0 ? [Number(id)] : []
    })
  } catch {
    return []
  }
}

async function stubRollApi(page: Page, state: RollState): Promise<void> {
  const ordered = () => Array.from({ length: SERIES_COUNT }, (_, index) => index + 1)
  const nonSnoozed = async (request: Request): Promise<number[]> => {
    const snoozes = new Set(await browserSnoozes(request))
    return ordered().filter((id) => !snoozes.has(id))
  }
  const thread = (id: number) => ({
    id,
    title: seriesTitle(id),
    format: 'Comic',
    tags: [],
    issues_remaining: 2,
    queue_position: id,
    issue_id: id * 10,
    issue_number: '1',
    next_issue_id: id * 10,
    next_issue_number: '1',
    total_issues: 2,
    reading_progress: null,
    issues_read: 0,
    last_rating: null,
  })

  await page.addInitScript(() => localStorage.setItem('auth_token', 'test-access-token'))
  await page.context().route('**/api/**', async (route) => {
    const request = route.request()
    const path = new URL(request.url()).pathname

    if (path.endsWith('/v2/auth/me')) {
      return route.fulfill({ json: { id: 1, username: 'reader', email: 'reader@example.test', preferences: { theme: 'classic' } } })
    }
    if (path.endsWith('/v2/auth/refresh')) {
      return route.fulfill({ json: { access_token: 'test-access-token' } })
    }
    if (path.endsWith('/v2/auth/csrf')) {
      return route.fulfill({ json: { csrf_token: 'test-csrf' } })
    }

    if (path.endsWith('/roll/offer')) {
      // SAFETY: Playwright route body is the JSON sent by the app under test; snoozed_thread_ids is an optional number array.
      const body = request.postDataJSON() as { snoozed_thread_ids?: number[] }
      const sent = Array.isArray(body.snoozed_thread_ids) ? body.snoozed_thread_ids : []
      state.offerExclusions.push([...sent])
      const passed = state.pending
      if (passed != null) {
        const next = LADDER[Math.min(LADDER.indexOf(state.die) + 1, LADDER.length - 1)]
        state.die = next ?? state.die
      }
      const excluded = new Set([...sent, ...(passed == null ? [] : [passed])])
      const winner = ordered().find((id) => !excluded.has(id)) ?? 0
      state.pending = winner
      return route.fulfill({
        json: {
          ...thread(winner),
          thread_id: winner,
          die_size: state.die,
          result: 1,
          snoozed_thread_id: passed,
        },
      })
    }
    if (path.endsWith('/roll/dismiss-pending')) {
      state.pending = null
      return route.fulfill({ json: {} })
    }
    if (path.endsWith('/roll/dice-command')) {
      // SAFETY: Playwright route body is the JSON sent by the app under test; die is a ladder number when present.
      const body = request.postDataJSON() as { die?: number }
      // SAFETY: LADDER.includes confirms the posted die is a supported integer rung before it is committed.
      if (body.die !== undefined && LADDER.includes(body.die)) state.die = body.die
      return route.fulfill({ json: { die_after: state.die } })
    }
    if (path.endsWith('/roll/reset')) {
      state.die = 6
      state.pending = null
      return route.fulfill({ json: { die: 6, replayed: false } })
    }
    if (path.endsWith('/roll/die-state')) {
      return route.fulfill({ json: { die: state.die, default_die: 6, ladder: LADDER, last_roll: null } })
    }
    if (path.endsWith('/roll/eligible-issue-ids')) {
      const ids = (await nonSnoozed(request)).slice(0, state.die)
      return route.fulfill({
        json: {
          die: state.die,
          thread_ids: ids,
          issue_ids: ids.map((id) => id * 10),
          pool_reason: 'ready',
        },
      })
    }
    if (path.endsWith('/issues/cards')) {
      // SAFETY: Playwright route body is the JSON sent by the app under test; this harness only posts issue_ids.
      const body = request.postDataJSON() as { issue_ids: number[] }
      return route.fulfill({
        json: {
          items: body.issue_ids.map((issueId) => ({
            issue_id: issueId,
            thread_id: issueId / 10,
            thread_title: seriesTitle(issueId / 10),
            issue_number: '1',
            status: 'unread',
            mapping_state: 'unmapped',
            has_confirmed_identity: false,
            cover_image_url: null,
          })),
        },
      })
    }
    if (path.endsWith('/roll/bootstrap')) {
      const snoozes = await browserSnoozes(request)
      const ids = ordered().filter((id) => !snoozes.includes(id)).slice(0, state.die)
      return route.fulfill({
        json: {
          session_id: 1,
          user_id: 1,
          pending_thread_id: state.pending,
          last_rolled_result: state.pending == null ? null : 1,
          session_mode: {
            active_bandwidth: null,
            predicted_bandwidth: null,
            bandwidth_confidence: null,
            bandwidth_source: null,
            bandwidth_version: null,
            active_intent: null,
            predicted_intent: null,
            intent_confidence: null,
            intent_source: null,
            intent_version: null,
            session_mode_correction_guidance: null,
          },
          active_thread: state.pending == null ? null : thread(state.pending),
          roll_recovery: null,
          bandwidth: {
            predicted_bandwidth: null,
            active_bandwidth: null,
            confidence: null,
            source: null,
            mode_version: null,
          },
          rollable: ids.map((id) => ({
            thread: thread(id),
            issue: { id: id * 10, number: '1' },
            routes: [],
            overflow_routes_count: 0,
          })),
          pool_reason: 'ready',
          last_read: null,
          snoozed_threads: [],
          snoozed_count: snoozes.length,
          snoozed_thread_ids: snoozes,
          timezone: null,
        },
      })
    }
    if (path.endsWith('/reading-graph')) {
      return route.fulfill({
        json: {
          status: 'ok',
          cycles: [],
          cyclic_issue_ids: [],
          repairs: [],
          affected_lists: [],
          affected_threads: [],
          unresolved_reference_count: 0,
        },
      })
    }
    if (path.includes('/tags')) {
      return route.fulfill({ json: { tags: [], direct_tags: [], effective_tags: [] } })
    }
    if (path.endsWith('/comicvine')) return route.fulfill({ json: null })
    if (path.endsWith('/reader-context')) return route.fulfill({ json: null })
    if (path.endsWith('/reading-orders')) return route.fulfill({ json: { reading_orders: [] } })
    if (path.endsWith('/connected')) return route.fulfill({ json: { connected_threads: [] } })
    if (/\/threads\/\d+$/.test(path)) return route.fulfill({ json: thread(state.pending ?? 1) })
    return route.fulfill({ json: [] })
  })
}

async function expectCommittedDie(page: Page, die: number): Promise<void> {
  // The rating view hides the die selector, so assert the committed readout on
  // the active roll instead of a button that only exists outside rating view.
  await expect(page.getByText(new RegExp(`Rolled 1 of d${die}\\b`))).toBeVisible()
}

async function expectCommittedPool(page: Page, firstSeries: number, die: number): Promise<void> {
  const pool = page.locator('[data-roll-pool]')
  await expect(pool).toBeVisible()
  await expect(pool).toHaveAttribute('aria-label', new RegExp(`^${die} in play,`))
  await expect(page.locator('#header-die-label')).toHaveText(`d${die}`)
  await expect(
    pool.getByRole('button', { name: new RegExp(`^Die face 1: ${seriesTitle(firstSeries)},`) }),
  ).toBeAttached()
  await expect(
    pool.getByRole('button', {
      name: new RegExp(`^Die face ${die}: ${seriesTitle(firstSeries + die - 1)},`),
    }),
  ).toBeAttached()
  await expect(pool.getByRole('button', { name: new RegExp(`^Die face ${die + 1}:`) })).toHaveCount(0)
}

async function expectNoSeries(page: Page, seriesId: number): Promise<void> {
  await expect(
    page.locator('[data-roll-pool]').getByRole('button', {
      name: new RegExp(`^Die face \\d+: ${seriesTitle(seriesId)},`),
    }),
  ).toHaveCount(0)
}

test.describe('Roll Again replenishes snoozed faces (#6029)', () => {
  test('d6 Roll Again commits d8 and refills the pool; manual dice and reload agree', async ({ page }) => {
    const state: RollState = { die: 6, pending: 1, offerExclusions: [] }
    await stubRollApi(page, state)
    await page.goto('/')
    await expect(page.getByTestId('rating-view-top')).toBeVisible()
    await expect(page.getByTestId('comic-header-title')).toContainText(seriesTitle(1))

    // The reported path: Roll Again without reading the pending comic.
    await page.getByTestId('reroll-offer').click()
    await expect(page.getByTestId('comic-header-title')).toContainText(seriesTitle(2))
    await expectCommittedDie(page, 8)
    expect(state.offerExclusions).toEqual([[]])

    // The pending selection and committed die survive reload before any cancel.
    await page.reload()
    await expect(page.getByTestId('comic-header-title')).toContainText(seriesTitle(2))
    await expectCommittedDie(page, 8)

    await page.getByRole('button', { name: 'Cancel roll', exact: true }).click()
    // d8 holds B-I: the snoozed A is replaced from rank 9, not dropped.
    await expectCommittedPool(page, 2, 8)
    await expectNoSeries(page, 1)

    // Manual die changes keep the snooze and re-project the same canonical pool.
    await page.getByRole('button', { name: 'd6', exact: true }).click()
    await expectCommittedPool(page, 2, 6)
    await expectNoSeries(page, 1)
    await page.getByRole('button', { name: 'd20', exact: true }).click()
    await expectCommittedPool(page, 2, 20)
    await expectNoSeries(page, 1)

    await page.reload()
    // A32: the browser owns the snooze set across reloads; canceling the pending
    // roll above intentionally leaves no rating-view selection to restore.
    await expectCommittedPool(page, 2, 20)
    await expectNoSeries(page, 1)

    // The same browser context owns the cookie: another tab and mobile gallery
    // must see the committed d20 window too.
    const mobile = await page.context().newPage()
    await mobile.setViewportSize({ width: 390, height: 844 })
    await mobile.goto('/')
    await expect(mobile.getByTestId('roll-mobile-gallery')).toBeVisible()
    await expect(
      mobile.locator('[data-roll-pool]').getByRole('button', {
        name: /^Die face 20: Series 21,/,
      }),
    ).toBeAttached()
    await expect(
      mobile.locator('[data-roll-pool]').getByRole('button', { name: /^Die face \d+: Series 1,/ }),
    ).toHaveCount(0)
    await mobile.close()
  })

  test('consecutive rerolls accumulate snoozes and advance exactly one rung', async ({ page }) => {
    const state: RollState = { die: 6, pending: 1, offerExclusions: [] }
    await stubRollApi(page, state)
    await page.goto('/')
    await expect(page.getByTestId('rating-view-top')).toBeVisible()

    for (const [winner, die] of [[2, 8], [3, 10], [4, 12]] as const) {
      await page.getByTestId('reroll-offer').click()
      await expect(page.getByTestId('comic-header-title')).toContainText(seriesTitle(winner))
      await expectCommittedDie(page, die)
    }
    // Each offer carries every earlier snooze; none is reinstated or double-recorded.
    expect(state.offerExclusions).toEqual([[], [1], [1, 2]])

    await page.getByRole('button', { name: 'Cancel roll', exact: true }).click()
    await expectCommittedPool(page, 4, 12)
    for (const snoozed of [1, 2, 3]) await expectNoSeries(page, snoozed)

    await page.reload()
    await expectCommittedPool(page, 4, 12)
    for (const snoozed of [1, 2, 3]) await expectNoSeries(page, snoozed)
  })
})
