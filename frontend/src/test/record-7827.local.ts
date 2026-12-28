import { expect, test } from './fixtures'
import { FIXTURE_COVER_URL, installFixtures } from './rollStageFixtures'

const ROW_COUNT = 12

test.use({ hasTouch: true })

const rows = Array.from({ length: ROW_COUNT }, (_, index) => ({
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

test('record #7827 queue expand flow', async ({ page }) => {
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

  await page.goto('/queue')
  const cards = page.getByTestId('queue-thread-item')
  await expect(cards).toHaveCount(ROW_COUNT)
  await expect(cards.first().getByTestId('queue-thread-details')).toHaveCount(0)
  await page.waitForTimeout(1500)

  const firstToggle = cards.first().getByRole('button', { name: 'Show details for Series 1' })
  if (page.viewportSize()!.width < 500) {
    await firstToggle.tap()
  } else {
    await firstToggle.click()
  }
  await expect(cards.first().getByTestId('queue-thread-details')).toBeVisible()
  await page.waitForTimeout(2500)

  const closeToggle = cards.first().getByRole('button', { name: 'Hide details for Series 1' })
  if (page.viewportSize()!.width < 500) {
    await closeToggle.tap()
  } else {
    await closeToggle.click()
  }
  await expect(cards.first().getByTestId('queue-thread-details')).toHaveCount(0)
  await page.waitForTimeout(1000)
})
