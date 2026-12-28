/**
 * #8214 browser audit: My Comics search results keep the same single-column
 * short wide row list as the base My Comics view at phone (390x844) and
 * desktop (1440x900) sizes instead of switching to narrow two-column tiles.
 */
import { expect, test } from './fixtures'
import { FIXTURE_COVER_URL, installFixtures } from './rollStageFixtures'

const rows = [
  {
    id: 101,
    title: 'Ultimate Black Panther',
    status: 'active',
    queue_position: 21,
    next_unread_issue_number: '13',
    issues_remaining: 12,
    total_issues: 24,
    series_cover_image_url: FIXTURE_COVER_URL,
    series_metadata: null,
    is_blocked: false,
    blocking_reasons: [],
    tags: [],
    notes: null,
  },
  {
    id: 102,
    title: 'Black Panther by Christopher Priest: The Client and Other Stories',
    status: 'active',
    queue_position: 28,
    next_unread_issue_number: '3',
    issues_remaining: 4,
    total_issues: 24,
    series_cover_image_url: FIXTURE_COVER_URL,
    series_metadata: null,
    is_blocked: false,
    blocking_reasons: [],
    tags: [],
    notes: null,
  },
  {
    id: 103,
    title: 'Saga of the Swamp Thing',
    status: 'active',
    queue_position: 30,
    next_unread_issue_number: '1',
    issues_remaining: 8,
    total_issues: 8,
    series_cover_image_url: FIXTURE_COVER_URL,
    series_metadata: null,
    is_blocked: false,
    blocking_reasons: [],
    tags: [],
    notes: null,
  },
]

test('#8214 My Comics search results keep the base single-column list', async ({ page }) => {
  await installFixtures(page, { value: 6 })
  await page.route('**/api/v2/threads?*', async (route) => {
    const request = route.request()
    if (request.method() !== 'GET') return route.fallback()
    const url = new URL(request.url())
    if (url.pathname !== '/api/v2/threads') return route.fallback()
    const otherCollection = url.searchParams.has('collection')
    const search = (url.searchParams.get('search') ?? '').trim().toLowerCase()
    const matched = search ? rows.filter((row) => row.title.toLowerCase().includes(search)) : rows
    return route.fulfill({
      json: {
        threads: otherCollection ? [] : matched,
        active_count: otherCollection ? 0 : rows.length,
        total_count: rows.length,
        filtered_count: otherCollection ? 0 : matched.length,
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
  await expect(cards).toHaveCount(rows.length)
  const listWidth = await page.getByTestId('queue-thread-list').evaluate((node) => node.getBoundingClientRect().width)
  const readGeometry = () => cards.evaluateAll((nodes) => nodes.map((node) => {
    const rect = node.getBoundingClientRect()
    const heading = node.querySelector('h3')
    return {
      width: rect.width,
      titleWidth: heading?.getBoundingClientRect().width ?? 0,
      titleHeight: heading?.getBoundingClientRect().height ?? 0,
    }
  }))
  const baseGeometry = await readGeometry()

  const search = page.getByRole('textbox', { name: 'Search series' })
  await search.fill('black pa')
  await search.press('Enter')
  await expect(cards).toHaveCount(2)
  await expect(page.getByTestId('queue-gallery-row')).toHaveCount(0)

  const geometry = await readGeometry()
  for (const [index, card] of geometry.entries()) {
    expect(card.width, 'search rows span the list instead of sitting in tiles').toBeGreaterThan(listWidth * 0.8)
    expect(Math.abs(card.width - baseGeometry[index].width), 'search rows match the base My Comics row width').toBeLessThanOrEqual(1)
    expect(Math.abs(card.titleWidth - baseGeometry[index].titleWidth), 'search titles match the base title width').toBeLessThanOrEqual(1)
    expect(Math.abs(card.titleHeight - baseGeometry[index].titleHeight), 'search titles match the base title height').toBeLessThanOrEqual(1)
  }
  const noHorizontalScroll = await page.evaluate(
    () => document.documentElement.scrollWidth <= window.innerWidth + 1,
  )
  expect(noHorizontalScroll, 'search rows must not scroll sideways at 390px or 1440px').toBe(true)
})
