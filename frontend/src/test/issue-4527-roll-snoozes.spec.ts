import { test, expect } from '@playwright/test'

const exhaustedMessage = 'No other eligible comics remain. Reset Dice to clear temporary snoozes, or wait until tomorrow.'

for (const count of [1, 25]) {
  test(`daily snoozes with ${count} eligible comics`, async ({ page }) => {
    let pending = 1
    let resets = 0
    const thread = (id: number) => ({
      id, title: `Daily Comic ${id}`, tags: [],
      issues_remaining: 2, queue_position: id, issue_id: id * 10,
      issue_number: '1', next_issue_id: id * 10, next_issue_number: '1',
      total_issues: 2, reading_progress: null,
    })
    await page.addInitScript(() => localStorage.setItem('auth_token', 'test-access-token'))
    // Seed the browser-owned pending selection for series 1 (#6493): the
    // Roll page restores it on load instead of a server pending pointer.
    await page.addInitScript(() => {
      // Seed once per browser context: later navigations must observe the
      // selection the offer/cancel flow itself wrote or cleared.
      const marker = 'comicpile:4527-seeded'
      if (!localStorage.getItem(marker)) {
        localStorage.setItem(marker, '1')
        localStorage.setItem('comicpile:roll-pending-selection:1', JSON.stringify({
          threadId: 1, issueId: 10, title: 'Daily Comic 1', issueNumber: '1',
          nextIssueId: 10, nextIssueNumber: '1', result: 1,
          issuesRemaining: 2, queuePosition: 1, totalIssues: 2, readingProgress: null,
        }))
      }
    })
    await page.context().route('**/api/**', async route => {
      const request = route.request()
      const path = new URL(request.url()).pathname
      if (path.endsWith('/v2/auth/me')) {
        return route.fulfill({ json: { id: 1, username: 'reader', email: 'reader@example.test', preferences: { theme: 'classic' } } })
      }
      if (path.endsWith('/v2/auth/refresh')) return route.fulfill({ json: { access_token: 'test-access-token' } })
      if (path.endsWith('/v2/auth/csrf')) return route.fulfill({ json: { csrf_token: 'test-csrf' } })
      if (path.endsWith('/roll/offer')) {
        if (count === 1) return route.fulfill({ status: 400, json: { detail: exhaustedMessage } })
        // SAFETY: this route receives the real Roll client payload; the assertion below checks its exclusion array.
        const body = request.postDataJSON() as { snoozed_thread_ids: number[] }
        expect(body.snoozed_thread_ids).toEqual([])
        pending = 2
        return route.fulfill({ json: { ...thread(2), thread_id: 2, die_size: 20, result: 1, snoozed_thread_id: 1 } })
      }
      if (path.endsWith('/roll/dismiss-pending')) {
        pending = 0
        return route.fulfill({ json: {} })
      }
      if (path.endsWith('/roll/reset')) {
        resets += 1
        pending = 0
        return route.fulfill({ json: { die: 6, replayed: false } })
      }
      const browserSnoozes = async (): Promise<number[]> => {
        const cookie = (await request.allHeaders()).cookie ?? ''
        return cookie.includes('comicpile_roll_snoozes=%5B1%5D') ? [1] : []
      }
      // RollPage reads the die and the ordered pool from scoped resources, not
      // Seed them here so a reload rehydrates the committed d20
      // window (series 2-21) instead of silently falling back to d6 (#6029).
      if (path.endsWith('/roll/die-state')) {
        return route.fulfill({ json: { die: 20, default_die: 6, ladder: [2, 4, 6, 8, 10, 12, 20], last_roll: null } })
      }
      if (path.endsWith('/roll/eligible-issue-ids')) {
        const excluded = await browserSnoozes()
        const ids = Array.from({ length: count }, (_, i) => i + 1).filter(id => !excluded.includes(id)).slice(0, 20)
        return route.fulfill({ json: {
          die: 20,
          thread_ids: ids,
          issue_ids: ids.map(id => id * 10),
          pool_reason: 'ready',
        } })
      }
      if (path.endsWith('/issues/cards')) {
        // SAFETY: the issues/cards mock route only receives bodies containing issue_ids from this test harness.
        const body = request.postDataJSON() as { issue_ids: number[] }
        return route.fulfill({ json: { items: body.issue_ids.map(issueId => ({
          issue_id: issueId,
          thread_id: issueId / 10,
          thread_title: `Daily Comic ${issueId / 10}`,
          issue_number: '1',
          status: 'unread',
          mapping_state: 'unmapped',
          has_confirmed_identity: false,
          cover_image_url: null,
        })) } })
      }
      if (path.endsWith('/reading-graph')) {
        return route.fulfill({ json: {
          status: 'ok', cycles: [], cyclic_issue_ids: [], repairs: [],
          affected_lists: [], affected_threads: [], unresolved_reference_count: 0,
        } })
      }
      if (path.includes('/tags')) return route.fulfill({ json: { tags: [], direct_tags: [], effective_tags: [] } })
      if (path.endsWith('/comicvine')) return route.fulfill({ json: null })
      if (path.endsWith('/reader-context')) return route.fulfill({ json: null })
      if (path.endsWith('/reading-orders')) return route.fulfill({ json: { reading_orders: [] } })
      if (path.endsWith('/connections')) return route.fulfill({ json: { connected_threads: [] } })
      if (/\/threads\/\d+$/.test(path)) return route.fulfill({ json: thread(pending || 1) })
      return route.fulfill({ json: [] })
    })
    await page.goto('/')
    await expect(page.getByTestId('rating-view-top')).toBeVisible()
    await page.getByTestId('reroll-offer').click()
    if (count === 1) {
      await expect(page.getByRole('alert')).toContainText('No other eligible comics remain.')
      expect(resets).toBe(0)
      await page.getByRole('button', { name: 'Reset Dice', exact: true }).click()
      await expect(page.getByTestId('reset-dice')).toBeVisible()
      await page.getByTestId('reset-dice').click()
      await expect.poll(() => resets).toBe(1)
      await expect(page.getByTestId('rating-view-top')).not.toBeVisible()
    } else {
      await expect(page.getByTestId('comic-header-title')).toContainText('Daily Comic 2')
      await page.getByRole('button', { name: 'Cancel roll', exact: true }).click()
      await expect(page.locator('[data-roll-pool]')).toBeVisible()
      // Eligible faces now live in the compact picker (#6045). The snoozed
      // series stays out of the authoritative mapping on every rehydration.
      const checkFaces = async (target: typeof page) => {
        await target.getByTestId('roll-candidates-trigger').click()
        const dialog = target.getByTestId('roll-candidates-dialog')
        await expect(dialog.getByRole('button', { name: /Die face \d+: Daily Comic 1,/ })).toHaveCount(0)
        await expect(dialog.getByRole('button', { name: /Die face 20: Daily Comic 21,/ })).toBeAttached()
        await target.keyboard.press('Escape')
      }
      await checkFaces(page)
      await page.reload()
      // The pending winner restores into the rating view on reload; cancel
      // it (browser-local) to return to the pool this check measures.
      await expect(page.getByTestId('rating-view-top')).toBeVisible({ timeout: 20000 })
      await page.getByRole('button', { name: 'Cancel roll' }).click()
      await expect(page.locator('[data-roll-pool]')).toBeVisible()
      await checkFaces(page)

      // The same browser context owns the cookie in another tab. The hero die
      // and the picker replace the retired mobile gallery and desktop board.
      const secondTab = await page.context().newPage()
      await secondTab.setViewportSize({ width: 390, height: 844 })
      await secondTab.goto('/')
      await expect(secondTab.getByTestId('roll-stage')).toBeVisible()
      await checkFaces(secondTab)
      await secondTab.close()

      // Same browser session, different route: the cookie-owned snooze must
      // survive navigation away and back (#6029 acceptance).
      await page.goto('/queue')
      await page.goto('/')
      await expect(page.locator('[data-roll-pool]')).toBeVisible()
      await checkFaces(page)
    }
  })
}
