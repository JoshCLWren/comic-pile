/**
 * Issue #6514: shared ambient creator showcase strip on More and Reader Stats.
 *
 * Verifies the compact strip renders at mobile and desktop widths with no
 * horizontal overflow, only slideshow controls are focusable, and the page
 * makes one showcase request per visit with no polling and no ComicVine API
 * request.
 */
import { expect } from '@playwright/test'
import { test } from './fixtures'

const SHOWCASE_PATH = '/api/v2/creators/showcase'

function makeShowcaseResponse() {
  const cover =
    'data:image/svg+xml;utf8,' +
    encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="200" height="300"><rect width="200" height="300" fill="#445566"/><text x="20" y="160" fill="white" font-size="24">Cover</text></svg>')
  return {
    scenes: [
      {
        canonical_creator_key: 'creator:1',
        display_name: 'Grant Morrison',
        average_rating: 8.4,
        ratings_count: 12,
        coverage: { status: 'complete', rated_issue_count: 12, unrated_attributed_issue_count: 0 },
        issues: [
          { issue_id: 101, issue_number: '1', thread_id: 10, thread_title: 'Batman: The Long Halloween', effective_rating: 9.0, cover_url: cover },
          { issue_id: 102, issue_number: '2', thread_id: 10, thread_title: 'Batman', effective_rating: 8.0, cover_url: cover + '&2' },
          { issue_id: 103, issue_number: '3', thread_id: 10, thread_title: 'Batman', effective_rating: 8.5, cover_url: cover + '&3' },
        ],
      },
      {
        canonical_creator_key: 'creator:2',
        display_name: 'Jeff Lemire',
        average_rating: 7.1,
        ratings_count: 20,
        coverage: { status: 'complete', rated_issue_count: 20, unrated_attributed_issue_count: 0 },
        issues: [
          { issue_id: 201, issue_number: '5', thread_id: 20, thread_title: 'Animal Man', effective_rating: 7.5, cover_url: cover + '&4' },
        ],
      },
    ],
    fallback: { issues: [] },
  }
}

async function assertNoHorizontalOverflow(page: import('@playwright/test').Page) {
  const overflow = await page.evaluate(() => {
    const el = document.documentElement
    return { scrollWidth: el.scrollWidth, clientWidth: el.clientWidth }
  })
  expect(overflow.scrollWidth).toBeLessThanOrEqual(overflow.clientWidth + 1)
}

/**
 * #6514 compact layout: the active issue title and its score each own a
 * vertical slot. A wrapping title must never overlap the score below it.
 */
async function assertCompactLayout(page: import('@playwright/test').Page) {
  const strip = page.getByTestId('creator-showcase-strip')
  const title = strip.getByTestId('showcase-issue-title').filter({ visible: true }).first()
  const score = strip.getByTestId('showcase-issue-score').filter({ visible: true }).first()
  await expect(title).toBeVisible()
  await expect(score).toBeVisible()
  await expect(score).toContainText('Rated')

  const [titleBox, scoreBox] = await Promise.all([title.boundingBox(), score.boundingBox()])
  expect(titleBox).not.toBeNull()
  expect(scoreBox).not.toBeNull()
  if (titleBox && scoreBox) {
    expect(titleBox.y + titleBox.height).toBeLessThanOrEqual(scoreBox.y + 1)
  }
}

async function assertOnlyControlsFocusable(page: import('@playwright/test').Page) {
  const focusable = await page.locator('[data-testid="creator-showcase-strip"]').evaluate((root) => {
    const nodes = Array.from(root.querySelectorAll<HTMLElement>('a,button,input,select,textarea,[tabindex]'))
    return nodes
      .filter((el) => !el.hasAttribute('disabled') && el.tabIndex !== -1)
      .map((el) => ({
        tag: el.tagName.toLowerCase(),
        label: el.getAttribute('aria-label') || el.textContent?.trim() || '',
      }))
  })
  expect(focusable.length).toBeGreaterThan(0)
  for (const el of focusable) {
    if (el.tag === 'a') {
      // The creator link is meaningful foreground navigation, not decoration.
      expect(el.label).toBe('Grant Morrison')
      continue
    }
    expect(el.tag).toBe('button')
    expect(el.label).toMatch(/Previous creator|Next creator|Pause slideshow|Play slideshow/)
  }
}

test.describe('Creator showcase strip (#6514)', () => {
  test('renders on More and Reader Stats with one showcase request per visit and no ComicVine polling', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const showcaseRequests: string[] = []
    const comicVineRequests: string[] = []
    const allRequests: string[] = []

    await page.route('**/api/v2/creators/showcase**', async (route) => {
      showcaseRequests.push(route.request().url())
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify(makeShowcaseResponse()),
      })
    })

    page.on('request', (req) => {
      const url = req.url()
      allRequests.push(url)
      if (url.includes('comicvine') || url.includes('/api/v2/comicvine')) {
        comicVineRequests.push(url)
      }
    })

    // Visit 1: More (desktop)
    await page.setViewportSize({ width: 1280, height: 900 })
    await page.goto('/more')
    await expect(page.getByRole('heading', { name: 'More' })).toBeVisible()
    const moreStrip = page.getByTestId('creator-showcase-strip')
    await expect(moreStrip).toBeVisible()
    await expect(moreStrip.getByText('Grant Morrison')).toBeVisible()
    await assertNoHorizontalOverflow(page)
    await assertOnlyControlsFocusable(page)
    await expect.poll(() => showcaseRequests.length).toBe(1)

    // Visit 2: Reader Stats (desktop) - full navigation counts as a visit
    await page.goto('/reader-stats')
    await expect(page.getByRole('heading', { name: 'Reading Stats' })).toBeVisible()
    const statsStrip = page.getByTestId('creator-showcase-strip')
    await expect(statsStrip).toBeVisible()
    await expect(statsStrip.getByText('Grant Morrison')).toBeVisible()
    await assertNoHorizontalOverflow(page)
    await assertOnlyControlsFocusable(page)
    await expect.poll(() => showcaseRequests.length).toBe(2)

    // Mobile widths
    await page.setViewportSize({ width: 390, height: 844 })
    await page.goto('/more')
    await expect(page.getByTestId('creator-showcase-strip')).toBeVisible()
    await assertNoHorizontalOverflow(page)
    await assertOnlyControlsFocusable(page)
    await assertCompactLayout(page)

    await page.goto('/reader-stats')
    await expect(page.getByTestId('creator-showcase-strip')).toBeVisible()
    await assertNoHorizontalOverflow(page)
    await assertOnlyControlsFocusable(page)
    await assertCompactLayout(page)

    // No polling / no ComicVine API requests.
    await page.waitForTimeout(1500)
    // 4 visits => 4 showcase requests (one per full page visit/load)
    expect(showcaseRequests.length).toBe(4)
    expect(comicVineRequests).toEqual([])
  })
})
