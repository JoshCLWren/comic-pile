import { test, expect } from '@playwright/test'

const snoozedIds = [11, 12, 13, 14]

test('snoozed bar on Roll expands and minimizes (#6931)', async ({ page }) => {
  // Constrained height deterministically reproduces the squeezed-pool
  // condition from the report (1760x850 with the full production chrome):
  // expanding the four snoozed comics shrinks the pool below the stage
  // minimum, which used to overflow over the disclosure (#6931).
  await page.setViewportSize({ width: 1760, height: 700 })
  await page.addInitScript(() => localStorage.setItem('auth_token', 'test-access-token'))
  await page.context().addCookies([{
    name: 'comicpile_roll_snoozes',
    value: encodeURIComponent(JSON.stringify(snoozedIds)),
    domain: 'localhost',
    path: '/',
  }])
  await page.context().route('**/api/**', async route => {
    const request = route.request()
    const path = new URL(request.url()).pathname
    if (path.endsWith('/v2/auth/me')) {
      return route.fulfill({ json: { id: 1, username: 'reader', email: 'reader@example.test', preferences: { theme: 'classic' } } })
    }
    if (path.endsWith('/v2/auth/refresh')) return route.fulfill({ json: { access_token: 'test-access-token' } })
    if (path.endsWith('/v2/auth/csrf')) return route.fulfill({ json: { csrf_token: 'test-csrf' } })
    if (path.endsWith('/roll/die-state')) {
      return route.fulfill({ json: { die: 6, default_die: 6, ladder: [2, 4, 6, 8, 10, 12, 20], last_roll: null } })
    }
    if (path.endsWith('/roll/eligible-issue-ids')) {
      const ids = [1, 2, 3, 4, 5, 6]
      return route.fulfill({ json: {
        die: 6,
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
    if (path.endsWith('/threads:batchGet')) {
      // SAFETY: the batchGet mock route only receives bodies containing thread_ids from this test harness.
      const body = request.postDataJSON() as { thread_ids: number[] }
      return route.fulfill({ json: {
        threads: body.thread_ids.map(id => ({
          id,
          title: `Snoozed Comic ${id}`,
          series_cover_image_url: null,
        })),
      } })
    }
    if (path.endsWith('/reading-graph')) {
      return route.fulfill({ json: {
        status: 'ok', cycles: [], cyclic_issue_ids: [], repairs: [],
        affected_lists: [], affected_threads: [], unresolved_reference_count: 0,
      } })
    }
    if (path.endsWith('/creators/showcase')) {
      const sceneIssues = Array.from({ length: 8 }, (_, i) => ({
        issue_id: 100 + i,
        thread_id: 200 + i,
        thread_title: `Wall Comic ${i + 1}`,
        issue_number: '1',
        effective_rating: null,
        cover_url: 'data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7',
      }))
      return route.fulfill({ json: {
        scenes: [{
          canonical_creator_key: 'wall-creator',
          display_name: 'Wall Creator',
          average_rating: null,
          ratings_count: null,
          issues: sceneIssues,
        }],
        fallback: { issues: [] },
      } })
    }
    if (path.includes('tagFilter')) return route.fulfill({ json: { tags: [], direct_tags: [], effective_tags: [] } })
    if (path.includes('/tags')) return route.fulfill({ json: { tags: [], direct_tags: [], effective_tags: [] } })
    if (path.endsWith('/comicvine')) return route.fulfill({ json: null })
    if (path.endsWith('/reader-context')) return route.fulfill({ json: null })
    if (path.endsWith('/reading-orders')) return route.fulfill({ json: { reading_orders: [] } })
    if (path.endsWith('/connections')) return route.fulfill({ json: { connected_threads: [] } })
    if (/\/threads\/\d+$/.test(path)) {
      // SAFETY: this route pattern captures only the numeric thread id segment.
      const id = Number(path.match(/\/threads\/(\d+)$/)?.[1] ?? 1)
      return route.fulfill({ json: {
        id, title: `Snoozed Comic ${id}`, tags: [],
        issues_remaining: 2, queue_position: id, issue_id: id * 10,
        issue_number: '1', next_issue_id: id * 10, next_issue_number: '1',
        total_issues: 2, reading_progress: null,
      } })
    }
    return route.fulfill({ json: [] })
  })

  await page.goto('/')
  await expect(page.locator('[data-roll-pool]')).toBeVisible()

  const disclosure = page.getByRole('button', { name: /Snoozed \(4\)/ })
  await expect(disclosure).toBeVisible()
  await expect(disclosure).toHaveAttribute('aria-expanded', 'false')
  await expect(page.getByText('Snoozed Comic 11')).toHaveCount(0)

  await disclosure.click()
  await expect(disclosure).toHaveAttribute('aria-expanded', 'true')
  await expect(page.getByText('Snoozed Comic 11')).toBeVisible()
  await expect(page.getByText('Snoozed Comic 14')).toBeVisible()

  // Geometry invariant (#6931): expanding squeezes the pool below the die
  // stage's minimum size. The stage must never extend over the disclosure;
  // before the fix it overflowed the pool and intercepted the click.
  const stageBottom = await page.locator('[data-testid="roll-stage"]').evaluate(el => el.getBoundingClientRect().bottom)
  const disclosureTop = await disclosure.evaluate(el => el.getBoundingClientRect().top)
  expect(stageBottom).toBeLessThanOrEqual(disclosureTop)

  // The reported failure (#6931): clicking the expanded (down-pointing
  // chevron at the disclosure's left edge) must minimize the snoozed
  // comics again.
  await disclosure.click({ position: { x: 24, y: 17 } })
  await expect(disclosure).toHaveAttribute('aria-expanded', 'false')
  await expect(page.getByText('Snoozed Comic 11')).toHaveCount(0)
})
