import { test, expect } from '@playwright/test'

// Following and Discover share one bounded, read-only navigation: the shared
// catalog is reader-initiated, so a cold Discover load reads no catalog page,
// and every catalog page is requested at the bounded page size.
for (const width of [390, 1440]) {
  test(`Following and Discover share bounded, read-only navigation at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 844 })
    await page.addInitScript(() => {
      localStorage.setItem('auth_token', 'fixture')
      Object.assign(window, { __COMIC_PILE_ACCESS_TOKEN: 'fixture' })
    })
    const writes: string[] = []
    const catalogs: URL[] = []
    await page.route('**/api/**', route => {
      const request = route.request()
      const url = new URL(request.url())
      const key = url.pathname.split('/').pop() ?? ''
      if (request.method() !== 'GET') writes.push(request.method() + ' ' + url.pathname)
      if (['globalCblDefinitions', 'cblSources'].includes(key)) catalogs.push(url)
      const search = url.searchParams.get('filter') === 'q:Omega'
      const includeMine = url.searchParams.get('include_mine') === 'true'
      const sharedPage = url.searchParams.get('page_token')
      const sharedOrders = url.searchParams.get('q') === 'Omega'
        ? sharedPage
          ? [{ id: 102, name: 'Omega later order', source_cbl_source_list_id: null, my_adoption_id: null, my_custom_cbl_list_id: null, mode: 'strict', entry_count: 2 }]
          : [
            { id: 101, name: 'Omega standalone', source_cbl_source_list_id: null, my_adoption_id: null, my_custom_cbl_list_id: null, mode: 'strict', entry_count: 2 },
            ...(includeMine ? [{ id: 100, name: 'Omega adapted', source_cbl_source_list_id: 91, my_custom_cbl_list_id: 7, my_adoption_id: 10, mode: 'loose', entry_count: 3 }] : []),
          ]
        : []
      const fixtures = {
        me: { id: 1, username: 'reader' },
        'reading-lists': Array.from({ length: 20 }, (_, i) => ({
          id: i + 1, name: 'List ' + (i + 1), issue_count: 1, mode: 'loose', read_count: 0, preview_issue_ids: [],
        })),
        globalCblDefinitions: { definitions: sharedOrders, next_page_token: !sharedPage && sharedOrders.length ? 'after-omega' : null },
        cblSources: {
          scope: search ? 'search' : 'folder', query: search ? 'Omega' : null, folder: '', breadcrumbs: [],
          folders: [], page: 1, page_size: 50, total: Number(search), catalog_total: 100, total_pages: 1,
          items: search ? [{
            id: 91, name: 'Omega fork', source_repository: 'JoshCLWren/CBL-ReadingLists',
            source_path: 'Omega.cbl', content_hash: 'xyz', declared_issue_count: 3,
          }] : [],
        },
      }
      const body = Object.entries(fixtures).find(([entryKey]) => entryKey === key)?.[1] ?? []
      return route.fulfill({ json: body })
    })
    await page.goto('/reading-lists')
    await page.locator('#reading-list-search').fill('List 20')
    await expect(page.getByRole('heading', { name: 'List 20' })).toBeVisible()
    expect(catalogs).toHaveLength(0)
    await page.getByRole('link', { name: 'Discover', exact: true }).click()
    await expect(page.getByRole('region', { name: 'Shared Reading Lists' })).toHaveCount(0)
    await expect(page.getByRole('button', { name: 'Browse shared orders' })).toBeVisible()
    const input = page.getByLabel('Search reading lists')
    await input.fill('Omega')
    await input.press('Enter')
    await expect(page.getByRole('button', { name: /Omega fork/ })).toBeVisible()
    await page.getByRole('button', { name: 'Browse shared orders' }).click()
    await expect(page.getByRole('article', { name: 'Omega standalone' })).toBeVisible()
    await expect(page.getByRole('article', { name: 'Omega adapted' })).toHaveCount(0)
    await page.getByRole('button', { name: 'More shared lists' }).click()
    await expect(page.getByRole('article', { name: 'Omega later order' })).toBeVisible()
    await expect(page.getByRole('button', { name: 'More shared lists' })).toHaveCount(0)
    await expect(input).toHaveValue('Omega')
    await expect(page.getByRole('button', { name: /Omega fork/ })).toHaveCount(0)
    // New-to-me is the default: the followed shared order stays hidden.
    await expect(page.getByRole('link', { name: 'Open my list' })).toHaveCount(0)
    const includeMine = page.getByLabel('Include my lists')
    await expect(includeMine).not.toBeChecked()
    await includeMine.click()
    await expect(includeMine).toBeChecked()
    await expect(page).toHaveURL(/include=mine/)
    await expect(page.getByRole('link', { name: 'Open my list' })).toHaveAttribute('href', '/reading-lists/7')
    await expect(page.getByRole('article', { name: 'Omega later order' })).toHaveCount(0)
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width)
    await expect(page.getByRole('link', { name: /Omega fork|View original source/ })).toHaveAttribute('href', '/reading-lists?view=discover&q=Omega&include=mine&list=91')
    expect(catalogs).toHaveLength(5)
    expect(catalogs.every(url => url.searchParams.get('page_size') === '50')).toBe(true)
    expect(writes).toEqual([])
    await page.goBack()
    await expect(includeMine).not.toBeChecked()
    await page.goForward()
    await expect(includeMine).toBeChecked()
    await expect(page.getByRole('link', { name: 'Open my list' })).toHaveAttribute('href', '/reading-lists/7')
    await page.getByRole('button', { name: 'Browse catalog folders' }).click()
    await expect(input).toHaveValue('Omega')
    await expect(page.getByRole('button', { name: /Omega fork/ })).toBeVisible()
    await expect(page.getByRole('region', { name: 'Shared Reading Lists' })).toHaveCount(0)
    expect(writes).toEqual([])
  })
}
