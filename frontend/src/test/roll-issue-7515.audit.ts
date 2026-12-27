import { expect, test } from './fixtures'
import { installFixtures } from './rollStageFixtures'
import { openRollCandidates } from './rollCandidates'
import { rollPoolThreadByTitle } from './helpers'

// Both Rendered UI Audit viewports exercise the real Roll screen. The backend
// HTTP parity test separately proves the mutation payload equals native GETs.
test('#7515 saving a tag filter changes the pool without a follow-up GET', async ({ page }) => {
  await installFixtures(page, { value: 6 }, { eligibleCount: 2 })
  const tag = { id: 71, name: 'Skip series', normalized_name: 'skip series', scope: 'private', owner_user_id: 1, color: '#DC2626', created_at: '', updated_at: '' }
  const neutral = { active: false, include_mode: 'any', include_tags: [], exclude_tags: [] }
  await page.route('**/api/v2/roll/tagFilters*', async route => {
    if (route.request().method() !== 'PUT') return route.fulfill({ json: neutral })
    return route.fulfill({ json: {
      ...neutral, active: true, exclude_tags: [tag], pool_version: 20, snoozed_thread_ids: [],
      die_state: { die: 6, default_die: 6, ladder: [2, 4, 6, 8, 10, 12, 20], last_roll: null },
      eligible_issue_ids: {
        die: 6, issue_ids: [10], thread_ids: [1], pool_reason: 'ready', graph_status: 'ok', pool_version: 20,
        face_plan: { die: 6, comic_count: 1, requires_roll: false, resolving_faces: [1],
          faces: [{ number: 1, kind: 'comic', thread_id: 1, issue_id: 10 }] },
      },
    } })
  })
  await page.route('**/api/v2/tags?*', route => route.fulfill({ json: { tags: [tag] } }))
  await page.route('**/api/v2/tags', route => route.fulfill({ json: { tags: [tag] } }))
  await page.goto('/')
  await openRollCandidates(page)
  await expect(rollPoolThreadByTitle(page, 'Stage Comic 2')).toBeVisible()
  await page.keyboard.press('Escape')
  const bar = page.getByTestId('roll-tag-filters')
  await bar.getByRole('button', { name: 'Filters', exact: true }).click()
  const filters = page.getByRole('dialog', { name: 'Roll filters' })
  await filters.getByRole('button', { name: 'Filter by tag' }).click()
  await filters.getByRole('group', { name: 'Skip series filter' }).getByRole('button', { name: 'Exclude' }).click()
  const reads: string[] = []
  page.on('request', request => {
    const path = new URL(request.url()).pathname
    if (request.method() === 'GET' && (path.endsWith('/roll/die-state') || path.endsWith('/roll/eligible-issue-ids'))) reads.push(path)
  })
  await filters.getByRole('button', { name: 'Save tag filters' }).click()
  await expect(filters.getByRole('list', { name: 'Active Roll tag filters' })).toContainText('Skip series')
  await page.keyboard.press('Escape')
  await expect(filters).toBeHidden()
  await openRollCandidates(page)
  await expect(rollPoolThreadByTitle(page, 'Stage Comic 1')).toBeVisible()
  await expect(rollPoolThreadByTitle(page, 'Stage Comic 2')).toHaveCount(0)
  expect(reads).toEqual([])
  await page.keyboard.press('Escape')
  let releaseOffer = () => {}
  let reportOffer = () => {}
  const held = new Promise<void>(resolve => { releaseOffer = resolve })
  const requested = new Promise<void>(resolve => { reportOffer = resolve })
  await page.route('**/api/v2/roll/offer', async route => {
    reportOffer()
    await held
    await route.fallback()
  })
  const die = page.locator('#main-die-3d')
  const title = page.getByTestId('comic-header-title')
  await page.clock.install({ time: new Date('2026-01-01T00:00:00Z') })
  await page.clock.pauseAt(new Date('2026-01-01T00:10:00Z'))
  await die.evaluate(button => button.addEventListener('click', () => {
    document.documentElement.dataset.auditClick = String(performance.now())
  }, { once: true }))
  const response = page.waitForResponse(res => res.url().endsWith('/api/v2/roll/offer') && res.request().method() === 'POST')
  try {
    await die.click()
    await requested
    await page.clock.runFor(2000)
    const elapsed = await page.evaluate(() => performance.now() - Number(document.documentElement.dataset.auditClick))
    expect(elapsed).toBeGreaterThanOrEqual(2000)
    await expect(title).toBeHidden()
  } finally {
    releaseOffer()
    // The response can arrive after this turn; let its landing animation finish.
    await page.clock.resume()
    // runFor flushes the timer-driven promise chains (seedFromOffer's
    // storage write, enterRatingView's state update) so React has re-rendered
    // the offered comic before the title assertion runs. fastForward would
    // fire the timers but return before the re-render settles.
    await page.clock.runFor(5_000)
  }
  expect((await response).ok()).toBe(true)
  // The app schedules the post-response throw after the XHR resolves, so only
  // advance the fake clock once the response has arrived (#7515).
  await page.clock.runFor(5_000)
  await expect(title).toContainText('Stage Comic 1')
})
