/**
 * #7827 browser audit: My Comics rows are short, wide rows whose details open
 * on expand. Runs at the rendered-audit phone (390x844) and desktop (1440x900)
 * viewports.
 */
import { expect, test } from './fixtures'
import { FIXTURE_COVER_URL, installFixtures } from './rollStageFixtures'

const ROW_COUNT = 12

// Touch is part of the #7827 acceptance contract (expand by mouse, touch and
// keyboard). Enable it for this audit so the phone project can tap the row.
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

test('#7827 Queue rows are short and wide with details on expand', async ({ page }) => {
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

  // Collapsed rows: detail sections are not rendered and the toggle says so.
  const first = cards.first()
  const second = cards.nth(1)
  await expect(first.getByTestId('queue-thread-details')).toHaveCount(0)
  await expect(first.getByText('Notes for Series 1')).toHaveCount(0)
  await expect(first.getByText('5 issues remaining')).toHaveCount(0)
  const collapsedToggle = first.getByRole('button', { name: 'Show details for Series 1' })
  await expect(collapsedToggle).toHaveAttribute('aria-expanded', 'false')
  await expect(second.getByTestId('queue-thread-details')).toHaveCount(0)

  // Wide rows: each row spans the list instead of sitting in a narrow card.
  // Collapsed rows stay short, and at 1440x900 ten rows fit on screen.
  const rowsGeometry = await cards.evaluateAll((nodes) => nodes.map((node) => {
    const rect = node.getBoundingClientRect()
    return { width: rect.width, height: rect.height }
  }))
  const listWidth = await page.getByTestId('queue-thread-list').evaluate((node) => node.getBoundingClientRect().width)
  expect(rowsGeometry[0].width).toBeGreaterThan(listWidth * 0.8)
  for (const row of rowsGeometry) {
    expect(row.height).toBeLessThanOrEqual(120)
  }
  const viewport = page.viewportSize()
  expect(viewport).not.toBeNull()
  if (viewport!.width >= 1440) {
    await expect(cards.nth(9)).toBeInViewport()
  }
  const noHorizontalScroll = await page.evaluate(
    () => document.documentElement.scrollWidth <= window.innerWidth + 1,
  )
  expect(noHorizontalScroll, 'rows must not scroll sideways at 390px or 1440px').toBe(true)

  const heightsBefore = await cards.evaluateAll((nodes) =>
    nodes.map((node) => node.getBoundingClientRect().height),
  )

  // Expanding one row shows its details in place.
  await collapsedToggle.click()
  await expect(first.getByTestId('queue-thread-details')).toBeVisible()
  await expect(first.getByText('Notes for Series 1')).toBeVisible()
  await expect(first.getByText('5 issues remaining')).toBeVisible()
  await expect(first.getByText('Fixture Press')).toBeVisible()
  const expandedToggle = first.getByRole('button', { name: 'Hide details for Series 1' })
  await expect(expandedToggle).toHaveAttribute('aria-expanded', 'true')

  // Expanding one row never changes the height of any other row.
  const heightsAfter = await cards.evaluateAll((nodes) =>
    nodes.map((node) => node.getBoundingClientRect().height),
  )
  expect(heightsAfter[0]).toBeGreaterThan(heightsBefore[0])
  expect(heightsAfter.slice(1)).toEqual(heightsBefore.slice(1))
  await expect(second.getByTestId('queue-thread-details')).toHaveCount(0)

  // Keyboard closes the row again and focus stays on its toggle.
  await expandedToggle.focus()
  await page.keyboard.press('Enter')
  await expect(first.getByTestId('queue-thread-details')).toHaveCount(0)
  await expect(first.getByRole('button', { name: 'Show details for Series 1' })).toBeFocused()

  // Touch expands and collapses a row on the phone-width viewport.
  if (viewport!.width < 500) {
    const touchToggle = second.getByRole('button', { name: 'Show details for Series 2' })
    await touchToggle.tap()
    await expect(second.getByTestId('queue-thread-details')).toBeVisible()
    const closeTouch = second.getByRole('button', { name: 'Hide details for Series 2' })
    await expect(closeTouch).toHaveAttribute('aria-expanded', 'true')
    await closeTouch.tap()
    await expect(second.getByTestId('queue-thread-details')).toHaveCount(0)
  }
})
