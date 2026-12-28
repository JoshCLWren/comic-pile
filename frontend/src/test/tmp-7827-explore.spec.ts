import { expect, test, type Page } from './fixtures'
import { FIXTURE_COVER_URL, installFixtures } from './rollStageFixtures'

const rows = Array.from({ length: 60 }, (_, index) => ({
  id: 101 + index,
  title: `Series ${index + 1}`,
  status: 'active',
  queue_position: index + 1,
  next_unread_issue_number: '1',
  issues_remaining: 5,
  total_issues: null,
  series_cover_image_url: FIXTURE_COVER_URL,
  series_metadata: { year: 2020, volume: 'Vol. 1', publisher: 'Fixture Press' },
  is_blocked: false,
  blocking_reasons: [],
  notes: `Notes for Series ${index + 1}`,
  tags: [],
}))

function rowFor(page: Page, title: string) {
  return page.getByTestId('queue-thread-item').filter({
    has: page.getByRole('button', { name: `Open ${title}`, exact: true }),
  })
}

test('explore long list expand menu and touch', async ({ page }) => {
  await installFixtures(page, { value: 6 })
  await page.route('**/api/v2/threads?*', async (route) => {
    const request = route.request()
    if (request.method() !== 'GET') return route.fallback()
    const url = new URL(request.url())
    if (url.pathname !== '/api/v2/threads') return route.fallback()
    const otherCollection = url.searchParams.has('collection')
    return route.fulfill({
      json: {
        threads: otherCollection ? [] : rows,
        active_count: otherCollection ? 0 : rows.length,
        total_count: rows.length,
        filtered_count: otherCollection ? 0 : rows.length,
        next_page_token: null,
      },
    })
  })
  await page.route('**/api/v2/reading-order-groups:resolveMemberships', (route) =>
    route.fulfill({ json: { memberships: [] } }),
  )
  await page.route('**/api/v2/reading-boundaries', (route) =>
    route.fulfill({ json: { evaluator: 'enabled', threads: {} } }),
  )
  await page.route('**/api/v2/queue-entries/*', async (route) => {
    const id = route.request().url().split('/').pop()!
    const body = route.request().postDataJSON() as { position: number }
    return route.fulfill({ json: { thread_id: Number(id), position: body.position, ordering_version: 2 } })
  })
  await page.goto('/queue')
  await expect(page.getByRole('button', { name: 'Show details for Series 1', exact: true })).toBeVisible()
  const firstRow = rowFor(page, 'Series 1')
  const secondRow = rowFor(page, 'Series 2')
  const hBefore = await firstRow.evaluate((n) => n.getBoundingClientRect().height)
  const secondTopBefore = await secondRow.evaluate((n) => n.getBoundingClientRect().top)
  await firstRow.getByRole('button', { name: 'Show details for Series 1', exact: true }).click()
  await expect(firstRow.getByTestId('queue-thread-details')).toBeVisible()
  const hAfter = await firstRow.evaluate((n) => n.getBoundingClientRect().height)
  const secondTopAfter = await secondRow.evaluate((n) => n.getBoundingClientRect().top)
  console.log('heights', { hBefore, hAfter, secondTopBefore, secondTopAfter, viewport: page.viewportSize() })
  expect(hAfter).toBeGreaterThan(hBefore)
  expect(secondTopAfter - secondTopBefore).toBeCloseTo(hAfter - hBefore, 0)
  // Drag expanded row to row 3
  const drag = firstRow.getByRole('button', { name: 'Drag to reorder' })
  const target = rowFor(page, 'Series 3')
  const patch = page.waitForRequest((r) => r.method() === 'PATCH' && r.url().includes('/api/v2/queue-entries/'))
  await drag.dragTo(target)
  const req = await patch
  console.log('patch', req.url(), req.postData())
  // Position menu on expanded row
  await firstRow.getByRole('button', { name: 'Series actions' }).click()
  await expect(page.getByRole('menuitem', { name: 'Move to front' })).toBeVisible()
  await page.getByRole('menuitem', { name: 'Move to front' }).click()
  await expect(firstRow.getByTestId('queue-thread-details')).toBeVisible()
  // scroll to bottom row and expand
  await page.evaluate(() => {
    const root = document.getElementById('root')
    if (root) root.scrollTop = root.scrollHeight
  })
  const lastToggle = page.getByRole('button', { name: 'Show details for Series 60', exact: true })
  await expect(lastToggle).toBeVisible()
  const lastRow = rowFor(page, 'Series 60')
  await lastToggle.click()
  await expect(lastRow.getByTestId('queue-thread-details')).toBeVisible()
  await expect(lastRow.getByText('Notes for Series 60')).toBeVisible()
  if (page.viewportSize()!.width < 500) {
    await page.evaluate(() => {
      const root = document.getElementById('root')
      if (root) root.scrollTop = 0
    })
    const touchRow = rowFor(page, 'Series 2')
    await expect(touchRow).toBeVisible()
    await touchRow.getByRole('button', { name: 'Show details for Series 2', exact: true }).tap()
    await expect(touchRow.getByTestId('queue-thread-details')).toBeVisible()
  }
})
