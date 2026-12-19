import { test, expect } from './fixtures'

/**
 * #7357: Following owns the two reading-list entry points, keeps the builder
 * hidden until requested, preserves search/page state through Discover, and
 * performs no list writes or editor-only reads.
 */
interface ListFixture {
  id: number
  name: string
  description: string | null
  mode: string
  issue_count: number
  read_count: number
  active_count: number
  preview_issue_ids: number[]
  updated_at: string
}
for (const width of [390, 1280]) {
  test(`Following entry points stay reachable and read-only at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: width === 390 ? 844 : 800 })
    await page.addInitScript(() => {
      localStorage.setItem('auth_token', 'fixture')
      Object.assign(window, { __COMIC_PILE_ACCESS_TOKEN: 'fixture' })
    })
    const writes: string[] = []
    const editorReads: string[] = []
    let lists: ListFixture[] = []
    await page.route('**/api/**', (route) => {
      const request = route.request()
      const url = new URL(request.url())
      const key = url.pathname.split('/').pop() ?? ''
      if (request.method() !== 'GET') writes.push(`${request.method()} ${url.pathname}`)
      if (/^\/api\/v2\/reading-lists\/\d+/.test(url.pathname)) {
        editorReads.push(`${request.method()} ${url.pathname}`)
      }
      const fixtures = {
        me: { id: 1, username: 'reader' },
        preferences: { user_id: 1, default_reading_list_mode: 'strict' },
        'reading-lists': lists,
        globalCblDefinitions: { definitions: [] },
        cblSources: {
          scope: 'folder', folder: '', query: null, breadcrumbs: [], folders: [], items: [],
          page: 1, total: 0, catalog_total: 0, page_size: 50, total_pages: 1,
          has_next: false, has_previous: false,
        },
      }
      function isFixtureKey(name: string): name is keyof typeof fixtures {
        return Object.hasOwn(fixtures, name)
      }
      return route.fulfill({ json: isFixtureKey(key) ? fixtures[key] : [] })
    })

    await page.goto('/reading-lists')
    await expect(page.getByRole('heading', { name: 'Following' })).toBeVisible()
    await expect(page.getByText(/No saved Reading Lists yet/)).toBeVisible()
    const add = page.getByRole('link', { name: 'Add reading list' })
    const create = page.getByRole('button', { name: 'Create custom list' })
    await expect(add).toHaveCount(1)
    await expect(create).toHaveCount(1)
    await expect(add).toBeInViewport()
    await expect(create).toBeInViewport()
    await expect(page.locator('section[aria-labelledby="custom-cbl-heading"]')).toHaveCount(0)
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width)

    // Keyboard order reaches both actions and opens the focused new-list state.
    await add.focus()
    await page.keyboard.press('Tab')
    await expect(create).toBeFocused()
    await page.keyboard.press('Enter')
    await expect(page.getByLabel('New custom CBL name')).toBeFocused()
    await expect(page.locator('section[aria-labelledby="custom-cbl-heading"]')).toHaveCount(1)
    await expect(page.getByLabel('Custom CBL', { exact: true })).toHaveCount(0)
    await page.getByRole('button', { name: 'Cancel' }).focus()
    await page.keyboard.press('Enter')
    await expect(page.getByLabel('New custom CBL name')).toHaveCount(0)
    await expect(create).toBeFocused()
    expect(writes).toEqual([])
    expect(editorReads).toEqual([])

    lists = Array.from({ length: 25 }, (_, index) => ({
      id: index + 1,
      name: `List ${index + 1}`,
      description: null,
      mode: 'loose',
      issue_count: 0,
      read_count: 0,
      active_count: 0,
      preview_issue_ids: [],
      updated_at: '2026-12-01T00:00:00Z',
    }))
    await page.goto('/reading-lists?page=2')
    await expect(page.getByText('Showing 7–12 of 25')).toBeVisible()
    const listSeven = page.getByRole('link', { name: /List 7/ })
    await expect(listSeven).toHaveAttribute('href', '/reading-lists/7')
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width)
    await page.getByRole('button', { name: 'Next' }).click()
    await expect.poll(() => new URL(page.url()).searchParams.get('page')).toBe('3')
    await expect(page.getByText('Showing 13–18 of 25')).toBeVisible()
    await page.getByRole('button', { name: 'Previous' }).click()
    await expect.poll(() => new URL(page.url()).searchParams.get('page')).toBe('2')

    await page.goto('/reading-lists?q=Green+%26+%23&page=2')
    const search = page.getByLabel('Search lists I follow')
    await expect(search).toHaveValue('Green & #')
    const discoverSearch = page.getByRole('link', { name: 'Search Discover for ‘Green & #’' })
    await expect(discoverSearch).toHaveAttribute(
      'href', '/reading-lists?view=discover&q=Green+%26+%23',
    )
    await expect(page.getByRole('button', { name: 'Clear search' })).toBeVisible()

    await add.focus()
    await page.keyboard.press('Enter')
    await expect.poll(() => new URL(page.url()).search).toBe('?view=discover')
    await expect(page.getByLabel('Search shared lists and sources')).toBeFocused()
    await page.goBack()
    await expect.poll(() => new URL(page.url()).search).toBe('?q=Green+%26+%23&page=2')
    await expect(page.getByLabel('Search lists I follow')).toHaveValue('Green & #')
    await expect(page.getByRole('link', { name: 'Add reading list' })).toBeFocused()
    expect(writes).toEqual([])
    expect(editorReads).toEqual([])
  })
}
