/**
 * Issue #7128: no application-generated `file://` (or other unsafe-scheme)
 * cover loads or provider links.
 *
 * Stored provider metadata can carry a malformed local-file URL. Before this
 * fix every render emitted it as an `<img>` load (and, in the detail view, a
 * clickable anchor), so Firefox logged a repeated "may not load or link to
 * file:///" security error. This spec stubs the library search with one
 * `file://` cover among valid ones and asserts, in real Chromium, that no
 * `file:` request is ever made, no DOM attribute carries a `file:` URL, and
 * the valid neighboring covers still load. It never matches Firefox's
 * console string; Firefox is not a factory requirement.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'

const COVER_HOST = 'file-guard.test'
const FILE_COVER = 'file:///covers/local-only.jpg'

function coverUrl(index: number): string {
  return `https://${COVER_HOST}/cover-${index}.svg`
}

function searchItem(index: number) {
  return {
    issue_id: 7128 + index,
    thread_id: 8128 + index,
    thread_title: `File Guard Series ${index}`,
    issue_number: String(index + 1),
    status: 'unread',
    position: index + 1,
    // Index 1 is the poisoned stored value; its neighbors stay valid.
    image_url: index === 1 ? FILE_COVER : coverUrl(index),
    effective_tags: [],
    facets: [],
  }
}

async function stubLibrarySearch(page: Page) {
  await page.route('**/api/v2/library/facets**', async (route) => {
    await route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({ groups: [] }),
    })
  })
  await page.route('**/api/v2/library/issueMatches**', async (route) => {
    await route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({
        items: [searchItem(0), searchItem(1), searchItem(2)],
        next_page_token: null,
        scope: 'queue',
      }),
    })
  })
  await page.route(`https://${COVER_HOST}/**`, async (route) => {
    await route.fulfill({
      status: 200,
      contentType: 'image/svg+xml',
      body: '<svg xmlns="http://www.w3.org/2000/svg" width="80" height="120"><rect width="80" height="120" fill="#334455"/></svg>',
    })
  })
}

async function openSearchPanel(page: Page) {
  const toggle = page.getByTestId('library-search-toggle')
  if ((await toggle.getAttribute('aria-expanded')) !== 'true') {
    await toggle.click()
  }
  await expect(toggle).toHaveAttribute('aria-expanded', 'true')
}

test.describe('Issue #7128: invalid local-file cover URLs', () => {
  test('never loads or links a file: URL while valid covers still render', async ({
    authenticatedPage: page,
  }) => {
    await stubLibrarySearch(page)

    const fileRequests: string[] = []
    const consoleErrors: string[] = []
    page.on('request', (request) => {
      if (request.url().startsWith('file:')) fileRequests.push(request.url())
    })
    page.on('console', (message) => {
      if (message.type() === 'error') consoleErrors.push(message.text())
    })

    await page.goto('/queue')
    await openSearchPanel(page)
    await expect(page.getByTestId('library-search-result')).toHaveCount(3)

    // All three rows rendered (including repeated renders of the poisoned
    // row); valid neighbors fetched and decoded exactly one SVG each.
    await page.waitForFunction(() => {
      const imgs = Array.from(
        document.querySelectorAll<HTMLImageElement>('[data-testid="library-search-result"] img'),
      )
      return imgs.length >= 2 && imgs.every((img) => img.complete && img.naturalWidth > 0)
    })

    // No `file:` URL reached the network, the DOM, or the console.
    expect(fileRequests).toEqual([])
    expect(consoleErrors.filter((text) => /file:/i.test(text))).toEqual([])
    const fileAttributes = await page.evaluate(() =>
      Array.from(document.querySelectorAll('*')).flatMap((element) =>
        Array.from(element.attributes)
          .filter((attr) => /file:/i.test(attr.value) && /^(src|srcset|href)$/i.test(attr.name))
          .map((attr) => `${element.tagName.toLowerCase()}[${attr.name}]`),
      ),
    )
    expect(fileAttributes).toEqual([])

    // The poisoned row shows the existing missing-art treatment instead of a
    // broken image: it is the only result row without a loaded image.
    const rows = page.getByTestId('library-search-result')
    await expect(rows.nth(1).locator('img')).toHaveCount(0)
    await expect(rows.nth(0).locator('img')).toHaveCount(1)
    await expect(rows.nth(2).locator('img')).toHaveCount(1)
  })
})
