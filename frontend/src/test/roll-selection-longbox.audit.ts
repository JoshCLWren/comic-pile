import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import { gateRollOffers } from './gatedRollOffers'

const VIEWPORTS = [
  { name: 'phone', width: 390, height: 844 },
  { name: 'desktop', width: 1440, height: 900 },
] as const

const DICE = [2, 4, 6, 8, 10, 12, 20] as const
const OFFER_DELAY_MS = 2000

function threadTitle(id: number): string {
  return `Longbox Comic ${id}`
}

async function installLongboxFixtures(page: Page): Promise<void> {
  await page.addInitScript(() => {
    localStorage.setItem('auth_token', 'test-access-token')
    localStorage.setItem('selectionAnimationPreference', 'longbox')
    localStorage.setItem(
      'selectionAnimationUnlock',
      JSON.stringify({ completedReads: 10, distinctSeriesRead: 0, completedRollCount: 0 }),
    )
    document.cookie = 'csrf_token=test-csrf; path=/'
  })

  await page.context().route('**/api/**', async (route) => {
    const url = new URL(route.request().url())
    const path = url.pathname

    if (path.endsWith('/v2/auth/me')) {
      return route.fulfill({ json: { id: 1, username: 'reader', email: 'reader@example.test', preferences: {} } })
    }
    if (path.endsWith('/v2/auth/refresh')) {
      return route.fulfill({ json: { access_token: 'test-access-token' } })
    }
    if (path.endsWith('/v2/auth/csrf')) {
      return route.fulfill({
        json: { csrf_token: 'test-csrf' },
        headers: { 'Set-Cookie': 'csrf_token=test-csrf; Path=/; Max-Age=86400; SameSite=Lax' },
      })
    }
    if (path.endsWith('/roll/die-state')) {
      return route.fulfill({ json: { die: 6, default_die: 6, ladder: [...DICE], last_roll: null } })
    }
    if (path.endsWith('/roll/eligible-issue-ids')) {
      // 7 eligible issues on a d6 => non-die pool; preference+unlock forces longbox.
      const ids = [1, 2, 3, 4, 5, 6, 7]
      return route.fulfill({
        json: {
          die: 6,
          thread_ids: ids,
          issue_ids: ids.map((id) => id * 10),
          pool_reason: 'ready',
        },
      })
    }
    if (path.endsWith('/issues/cards')) {
      // SAFETY: this fixture route only receives the Roll card batch body,
      // which is a plain object with an `issue_ids` array by contract.
      const body = route.request().postDataJSON() as { issue_ids: number[] }
      return route.fulfill({
        json: {
          items: (body.issue_ids ?? []).map((issueId) => ({
            issue_id: issueId,
            thread_id: issueId / 10,
            thread_title: threadTitle(issueId / 10),
            issue_number: String(issueId / 10),
            status: 'unread',
            mapping_state: 'unmapped',
            has_confirmed_identity: false,
            cover_image_url: null,
          })),
        },
      })
    }
    if (path.endsWith('/roll/offer')) {
      // Realistic injected latency is applied by the gated offer in the test.
      return route.fulfill({
        json: {
          thread_id: 2,
          result: 2,
          title: threadTitle(2),
          format: 'issue',
          issues_remaining: 2,
          queue_position: 2,
          die_size: 6,
          offset: 0,
          snoozed_count: 0,
          snoozed_thread_id: null,
          issue_id: 20,
          issue_number: '2',
          next_issue_id: null,
          next_issue_number: null,
          total_issues: 2,
          reading_progress: null,
          explanation: null,
          result_view: null,
        },
      })
    }
    const identityMatch = /\/v2\/comicvine\/issues\/(\d+)\/identity$/.exec(path)
    if (identityMatch) {
      const issueId = Number(identityMatch[1])
      const threadId = Math.floor(issueId / 10)
      return route.fulfill({
        json: {
          issue_id: issueId,
          thread_id: threadId,
          thread_title: threadTitle(threadId),
          has_confirmed_identity: false,
          comicvine_issue_id: null,
          confirmed_mappings: [],
          candidate_mappings: [],
          has_unresolved: false,
        },
      })
    }
    if (path.endsWith('/reading-graph')) {
      return route.fulfill({
        json: { status: 'ok', cycles: [], cyclic_issue_ids: [], repairs: [], affected_lists: [], affected_threads: [], unresolved_reference_count: 0 },
      })
    }
    if (path.endsWith('/v2/threads:batchGet')) {
      // SAFETY: this fixture route only receives the threads:batchGet body,
      // which is a plain object with a `thread_ids` array by contract.
      const body = route.request().postDataJSON() as { thread_ids?: number[] }
      return route.fulfill({
        json: {
          threads: (body.thread_ids ?? []).map((id) => ({
            id,
            title: threadTitle(id),
            series_cover_image_url: null,
          })),
        },
      })
    }
    const threadDetailMatch = /\/v2\/threads\/(\d+)$/.exec(path)
    if (threadDetailMatch && route.request().method() === 'GET') {
      const threadId = Number(threadDetailMatch[1])
      return route.fulfill({
        json: {
          id: threadId,
          title: threadTitle(threadId),
          status: 'active',
          issues_remaining: 2,
          queue_position: 1,
          total_issues: 2,
          notes: null,
          next_unread_issue_number: '2',
          last_rating: null,
        },
      })
    }
    if (path.endsWith('/v2/threads')) {
      return route.fulfill({ json: { threads: [], active_count: 0, next_page_token: null, filtered_count: 0 } })
    }
    if (path.endsWith('/v2/reading-boundaries')) {
      return route.fulfill({ json: { evaluator: 'enabled', threads: {} } })
    }
    if (path.includes('/tags/effective/threads/')) {
      return route.fulfill({ json: { target_type: 'Thread', target_id: 1, direct_tags: [], effective_tags: [] } })
    }
    if (path.endsWith('/v2/creators/showcase')) {
      return route.fulfill({ json: { scenes: [], fallback: { issues: [] } } })
    }
    if (path.endsWith('/ambientCovers')) {
      return route.fulfill({ json: { items: [], next_page_token: null } })
    }
    if (path.includes('/tags')) {
      return route.fulfill({ json: { tags: [], direct_tags: [], effective_tags: [] } })
    }
    if (path.endsWith('/comicvine')) return route.fulfill({ json: null })
    if (path.endsWith('/reader-context')) return route.fulfill({ json: null })
    if (path.endsWith('/reading-orders')) return route.fulfill({ json: { reading_orders: [] } })
    if (path.includes('/connections')) return route.fulfill({ json: { connected_threads: [] } })
    return route.fulfill({ json: [] })
  })
}

for (const viewport of VIEWPORTS) {
  test(`#8122 audit: longbox flip reveals the pre-decided winner at ${viewport.width}px`, async ({ page }) => {
    await page.clock.install()
    await page.setViewportSize(viewport)
    await installLongboxFixtures(page)
    const offers = await gateRollOffers(page)

    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await expect(page.getByTestId('roll-stage')).toBeVisible()

    const rollButton = page.getByTestId('main-die-3d')
    await expect(rollButton).toBeVisible()
    await rollButton.click()

    // Realistic injected latency on POST /api/v2/roll/offer.
    await offers[0].requested
    await page.clock.fastForward(OFFER_DELAY_MS)
    await expect(page.getByTestId('roll-longbox-animation')).toHaveCount(0)
    offers[0].release()
    await page.clock.resume()

    // The non-die longbox animation plays the pre-decided result (no extra server waits).
    const longbox = page.getByTestId('roll-longbox-animation')
    await expect(longbox).toBeVisible()
    await expect(longbox).toHaveAttribute('data-selection-animation', 'longbox')
    await expect(longbox).toContainText('Longbox Comic 2')
    await expect(longbox).toContainText('Issue #2')

    // The pulled-forward winner is the pre-decided issue.
    await expect(page.getByTestId('roll-longbox-winner')).toBeVisible()
    await expect(page.getByTestId('roll-longbox-result')).toContainText('Longbox Comic 2')
    await expect(page.getByTestId('roll-longbox-result')).toContainText('Issue #2')

    // No horizontal overflow while the animation is visible.
    const hasOverflow = await page.evaluate(() => {
      const el = document.documentElement
      return el.scrollWidth > el.clientWidth + 1
    })
    expect(hasOverflow).toBe(false)

    // Reveal completes on the same pre-decided issue (animation hands off to rating).
    await expect(longbox).toBeHidden({ timeout: 10000 })
    await expect(page.getByText('Longbox Comic 2').first()).toBeVisible()
  })

  test(`#8122 audit: longbox reduced motion reveals the pre-decided winner at ${viewport.width}px`, async ({ page }) => {
    await page.clock.install()
    await page.setViewportSize(viewport)
    await page.emulateMedia({ reducedMotion: 'reduce' })
    await installLongboxFixtures(page)
    const offers = await gateRollOffers(page)

    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await expect(page.getByTestId('roll-stage')).toBeVisible()

    await page.getByTestId('main-die-3d').click()

    await offers[0].requested
    await page.clock.fastForward(OFFER_DELAY_MS)
    offers[0].release()
    await page.clock.resume()

    // Reduced motion collapses to a static reveal: winner shown, no lingering longbox riffle.
    await expect(page.getByText('Longbox Comic 2').first()).toBeVisible({ timeout: 10000 })
    await expect(page.getByTestId('roll-longbox-animation')).toHaveCount(0)
  })
}
