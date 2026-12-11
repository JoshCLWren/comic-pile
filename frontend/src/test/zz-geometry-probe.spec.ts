import { expect, test } from './fixtures'

const COVER_ART =
  'data:image/svg+xml;base64,' +
  Buffer.from(
    '<svg xmlns="http://www.w3.org/2000/svg" width="400" height="600">' +
      '<rect width="400" height="600" fill="#9cdbe9"/></svg>',
  ).toString('base64')

const FACETS = {
  groups: [
    { kind: 'character', values: [{ kind: 'character', value: '11', name: 'Batman', count: 9 }] },
    { kind: 'team', values: [] },
    { kind: 'creator', values: [] },
    { kind: 'story_arc', values: [] },
    { kind: 'tag', values: [] },
  ],
  query: null,
}

function item(i: number) {
  return {
    issue_id: 100 + i,
    thread_id: 200 + i,
    thread_title: `Detective Comics ${i}`,
    issue_number: String(i),
    status: 'unread',
    position: i,
    image_url: COVER_ART,
    effective_tags: [],
    facets: [{ kind: 'character', value: '11', name: 'Batman' }],
  }
}

test('geometry probe', async ({ authenticatedPage: page }) => {
  await page.route('**/v2/library/facets*', (route) => route.fulfill({ json: FACETS }))
  await page.route('**/v2/library/issueMatches*', (route) => {
    const items = Array.from({ length: 25 }, (_, i) => item(i + 1))
    return route.fulfill({ json: { items, next_page_token: null, scope: 'queue' } })
  })

  for (const width of [1280, 390]) {
    await page.setViewportSize({ width, height: 900 })
    await page.goto('/queue', { waitUntil: 'domcontentloaded' })
    await expect(page.getByRole('button', { name: 'Add Series' }).first()).toBeVisible()
    await page.getByTestId('library-search-toggle').click()
    await expect(page.getByRole('heading', { name: 'Characters' })).toBeVisible()
    await expect(page.getByTestId('library-search-result').first()).toBeVisible()

    const report = await page.evaluate(() => {
      const rows = Array.from(
        document.querySelectorAll('[data-testid="library-search-result"]'),
      ) as HTMLElement[]
      const first = rows[0]
      const rowBox = first.getBoundingClientRect()
      const cover = first.querySelector('[data-testid="comic-issue-cover"]')?.getBoundingClientRect()
      const filters = document.querySelector('[data-testid="library-search-filters"]')!.getBoundingClientRect()
      const results = document.querySelector('[data-testid="library-search-results"]')!.getBoundingClientRect()
      const visible = rows.filter((r) => r.getBoundingClientRect().bottom <= window.innerHeight).length
      const overflowing = rows.filter((r) => r.getBoundingClientRect().right > document.documentElement.clientWidth + 1).length
      return {
        rowsTotal: rows.length,
        rowsVisibleInViewport: visible,
        rowHeight: Math.round(rowBox.height),
        rowWidth: Math.round(rowBox.width),
        coverWidth: cover ? Math.round(cover.width) : null,
        coverHeight: cover ? Math.round(cover.height) : null,
        filters: { x: Math.round(filters.x), w: Math.round(filters.width), y: Math.round(filters.y) },
        results: { x: Math.round(results.x), w: Math.round(results.width), y: Math.round(results.y) },
        overflowingRows: overflowing,
        docScrollWidth: document.documentElement.scrollWidth,
        docClientWidth: document.documentElement.clientWidth,
      }
    })
    console.log(`GEOMETRY width=${width} ${JSON.stringify(report)}`)
    await page.evaluate(() => sessionStorage.clear())
  }
})