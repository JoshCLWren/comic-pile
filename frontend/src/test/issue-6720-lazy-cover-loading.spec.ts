/**
 * Issue #6720: genuine lazy cover loading.
 *
 * The shared image primitive must let native lazy loading own the request. A
 * detached `Image()` warm-up on mount fetched every mounted cover immediately,
 * including covers far outside the viewport, and competed with visible art.
 *
 * This spec stubs the bounded library search with 75 covers and asserts real
 * network behavior: covers far below the viewport are not requested before the
 * reader scrolls, and the exact cover is requested once it comes into view.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'

const COVER_HOST = 'lazy-covers.test'
const PAGE_SIZE = 25
const PAGES = 3

function coverUrl(index: number): string {
  return `https://${COVER_HOST}/cover-${index}.svg`
}

function searchItem(index: number) {
  return {
    issue_id: 7000 + index,
    thread_id: 8000 + index,
    thread_title: `Lazy Cover Series ${index}`,
    issue_number: String(index + 1),
    status: 'unread',
    position: index + 1,
    image_url: coverUrl(index),
    effective_tags: [],
    facets: [],
  }
}

function pageOfItems(pageToken: string | null) {
  const start = pageToken === null ? 0 : Number(pageToken)
  const end = Math.min(start + PAGE_SIZE, PAGE_SIZE * PAGES)
  return {
    items: Array.from({ length: end - start }, (_, offset) => searchItem(start + offset)),
    next_page_token: end < PAGE_SIZE * PAGES ? String(end) : null,
    scope: 'queue',
  }
}

function coverIndexFromUrl(url: string): number | null {
  const match = /\/cover-(\d+)\.svg/.exec(url)
  return match ? Number(match[1]) : null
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
    const url = new URL(route.request().url())
    const pageToken = url.searchParams.get('page_token')
    await route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify(pageOfItems(pageToken)),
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

async function appendNextPage(page: Page, expectedCount: number) {
  await page.evaluate(() => {
    const button = document.querySelector('[data-testid="library-search-load-more"]')
    if (button instanceof HTMLButtonElement) button.click()
  })
  await expect(page.getByTestId('library-search-result')).toHaveCount(expectedCount)
}

test.describe('Issue #6720: native lazy cover loading', () => {
  test('requests only near covers up front and the exact distant cover after scroll', async ({
    authenticatedPage: page,
  }) => {
    await stubLibrarySearch(page)
    const requestedCovers: number[] = []
    page.on('request', (request) => {
      const index = coverIndexFromUrl(request.url())
      if (index !== null) requestedCovers.push(index)
    })

    await page.setViewportSize({ width: 1100, height: 620 })
    await page.goto('/queue')
    await openSearchPanel(page)
    await expect(page.getByTestId('library-search-result').first()).toBeVisible({ timeout: 20000 })

    // Load the full stubbed collection without scrolling the page. The load
    // more control is activated through the DOM so the click itself cannot
    // bring the distant rows into view.
    await appendNextPage(page, PAGE_SIZE * 2)
    await appendNextPage(page, PAGE_SIZE * 3)
    await page.evaluate(() => window.scrollTo(0, 0))
    // Deterministic readiness: the top covers have actually fetched and
    // decoded. The old detached preload started every mounted request at
    // mount time, so by this checkpoint a broken implementation would already
    // have requested the distant covers too.
    await expect
      .poll(() => requestedCovers.length, { message: 'visible covers should load' })
      .toBeGreaterThan(0)
    await page.waitForFunction(() => {
      const first = document.querySelector('[data-testid="library-search-result"] img')
      return first instanceof HTMLImageElement && first.complete && first.naturalWidth > 0
    })

    // Covers in the last third of a ~5000px list are far outside the lazy
    // prefetch distance; nothing may have fetched them before scrolling.
    expect(requestedCovers.filter((index) => index >= 50)).toEqual([])
    expect(requestedCovers.length).toBeLessThan(PAGE_SIZE * 3)

    const lastResult = page.getByTestId('library-search-result').last()
    await lastResult.scrollIntoViewIfNeeded()
    await expect.poll(() => requestedCovers.includes(PAGE_SIZE * PAGES - 1), {
      message: 'the last visible cover should load after scrolling to it',
    }).toBe(true)
  })
})
