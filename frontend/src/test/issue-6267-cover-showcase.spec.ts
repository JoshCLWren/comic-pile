/**
 * Issue #6514: shared ambient creator showcase strip on More and Reader Stats.
 *
 * Verifies the compact strip renders at mobile and desktop widths with no
 * horizontal overflow, rotates whole creator exhibits (creator link, canonical
 * average/rated count, ranked issues and scores together), exposes only the
 * creator link and slideshow controls to focus, and makes one showcase request
 * per visit with no polling and no ComicVine API request.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'

const SHOWCASE_PATH = '/api/v2/creators/showcase'

const CREATOR_A = {
  key: 'creator:1',
  name: 'Grant Morrison',
  average: 8.4,
  ratings: 12,
  issues: [
    { title: 'Batman: The Long Halloween', number: '1', rating: 9.0 },
    { title: 'Animal Man', number: '2', rating: 8.0 },
  ],
}

const CREATOR_B = {
  key: 'creator:2',
  name: 'Alan Moore',
  average: 7.2,
  ratings: 5,
  issues: [
    { title: 'Swamp Thing', number: '1', rating: 9.5 },
    { title: 'Watchmen', number: '2', rating: 8.5 },
  ],
}

function coverFor(label: string) {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="200" height="300"><rect width="200" height="300" fill="#445566"/><text x="20" y="160" fill="white" font-size="24">${label}</text></svg>`
  return 'data:image/svg+xml;utf8,' + encodeURIComponent(svg)
}

function makeShowcaseResponse() {
  const scene = (
    creator: typeof CREATOR_A,
    offset: number,
  ) => ({
    canonical_creator_key: creator.key,
    display_name: creator.name,
    average_rating: creator.average,
    ratings_count: creator.ratings,
    coverage: { status: 'complete', rated_issue_count: creator.ratings, unrated_attributed_issue_count: 0 },
    issues: creator.issues.map((issue, index) => ({
      issue_id: offset + index,
      issue_number: issue.number,
      thread_id: offset * 10,
      thread_title: issue.title,
      effective_rating: issue.rating,
      cover_url: coverFor(`${creator.key}-${index}`),
    })),
  })

  return {
    scenes: [scene(CREATOR_A, 100), scene(CREATOR_B, 200)],
    fallback: { issues: [] },
  }
}

async function assertNoHorizontalOverflow(page: Page) {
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
async function assertCompactLayout(page: Page) {
  const strip = page.getByTestId('creator-showcase-strip')
  const title = strip.getByTestId('showcase-issue-title').filter({ visible: true }).first()
  const score = strip.getByTestId('showcase-issue-score').filter({ visible: true }).first()
  await expect(title).toBeVisible()
  await expect(score).toBeVisible()
  await expect(score).toContainText('/5')

  const [titleBox, scoreBox] = await Promise.all([title.boundingBox(), score.boundingBox()])
  expect(titleBox).not.toBeNull()
  expect(scoreBox).not.toBeNull()
  if (titleBox && scoreBox) {
    expect(titleBox.y + titleBox.height).toBeLessThanOrEqual(scoreBox.y + 1)
  }
}

async function assertOnlyShowcaseFocusable(page: Page) {
  const focusable = await page.locator('[data-testid="creator-showcase-strip"]').evaluate((root) => {
    const nodes = Array.from(root.querySelectorAll<HTMLElement>('a,button,input,select,textarea,[tabindex]'))
    return nodes
      .filter((el) => !el.hasAttribute('disabled') && el.tabIndex !== -1)
      .map((el) => ({
        tag: el.tagName.toLowerCase(),
        label: el.getAttribute('aria-label') || el.textContent?.trim() || '',
        href: el.getAttribute('href'),
      }))
  })
  expect(focusable.length).toBeGreaterThan(0)
  for (const el of focusable) {
    if (el.tag === 'a') {
      // The native creator link is meaningful foreground content and stays
      // keyboard reachable; only decorative artwork is excluded.
      expect(el.href).toMatch(/^\/creators\//)
      expect(el.label).toMatch(/^View creator /)
    } else {
      expect(el.tag).toBe('button')
      expect(el.label).toMatch(/Previous creator|Next creator|Pause slideshow|Play slideshow/)
    }
  }
}

async function assertCreatorExhibit(
  page: Page,
  creator: typeof CREATOR_A,
) {
  const strip = page.getByTestId('creator-showcase-strip')
  const link = strip.getByRole('link', { name: `View creator ${creator.name}` })
  await expect(link).toBeVisible()
  await expect(link).toHaveAttribute('href', `/creators/${encodeURIComponent(creator.key)}`)
  await expect(strip.getByText(`Avg ${creator.average}/5`)).toBeVisible()
  await expect(strip.getByText(`${creator.ratings} rated`)).toBeVisible()
  for (const issue of creator.issues) {
    await expect(strip.getByText(issue.title)).toBeVisible()
    await expect(strip.getByText(`#${issue.number} · ${issue.rating.toFixed(1)}/5`)).toBeVisible()
  }
}

async function assertCreatorRotation(page: Page) {
  const strip = page.getByTestId('creator-showcase-strip')
  const pause = strip.getByRole('button', { name: 'Pause slideshow' })
  if (await pause.isVisible()) await pause.click()
  await assertCreatorExhibit(page, CREATOR_A)

  await strip.getByRole('button', { name: 'Next creator' }).click()
  await assertCreatorExhibit(page, CREATOR_B)
  for (const issue of CREATOR_A.issues) {
    await expect(strip.getByText(issue.title)).toHaveCount(0)
  }

  await strip.getByRole('button', { name: 'Previous creator' }).click()
  await assertCreatorExhibit(page, CREATOR_A)
  for (const issue of CREATOR_B.issues) {
    await expect(strip.getByText(issue.title)).toHaveCount(0)
  }
}

test.describe('Creator showcase strip (#6514)', () => {
  test('renders on More and Reader Stats with one showcase request per visit and no ComicVine polling', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const showcaseRequests: string[] = []
    const comicVineRequests: string[] = []

    await page.route(`${SHOWCASE_PATH}**`, async (route) => {
      showcaseRequests.push(route.request().url())
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify(makeShowcaseResponse()),
      })
    })

    page.on('request', (req) => {
      const url = req.url()
      if (url.includes('comicvine') || url.includes('/api/v2/comicvine')) {
        comicVineRequests.push(url)
      }
    })

    // Visit 1: More (desktop)
    await page.setViewportSize({ width: 1280, height: 900 })
    await page.goto('/more')
    await expect(page.getByRole('heading', { name: 'More' })).toBeVisible()
    await expect(page.getByTestId('creator-showcase-strip')).toBeVisible()
    await assertCreatorRotation(page)
    await assertNoHorizontalOverflow(page)
    await assertOnlyShowcaseFocusable(page)
    await expect.poll(() => showcaseRequests.length).toBe(1)

    // Visit 2: Reader Stats (desktop) - full navigation counts as a visit
    await page.goto('/reader-stats')
    await expect(page.getByRole('heading', { name: 'Reading Stats' })).toBeVisible()
    await expect(page.getByTestId('creator-showcase-strip')).toBeVisible()
    await assertCreatorRotation(page)
    await assertNoHorizontalOverflow(page)
    await assertOnlyShowcaseFocusable(page)
    await expect.poll(() => showcaseRequests.length).toBe(2)

    // Mobile widths
    await page.setViewportSize({ width: 390, height: 844 })
    await page.goto('/more')
    await expect(page.getByTestId('creator-showcase-strip')).toBeVisible()
    await assertCreatorRotation(page)
    await assertNoHorizontalOverflow(page)
    await assertOnlyShowcaseFocusable(page)
    await assertCompactLayout(page)

    await page.goto('/reader-stats')
    await expect(page.getByTestId('creator-showcase-strip')).toBeVisible()
    await assertCreatorRotation(page)
    await assertNoHorizontalOverflow(page)
    await assertOnlyShowcaseFocusable(page)
    await assertCompactLayout(page)

    // No polling / no ComicVine API requests.
    await page.waitForTimeout(1500)
    // 4 visits => 4 showcase requests (one per full page visit/load); switching
    // creators inside a visit never issues another metadata request.
    expect(showcaseRequests.length).toBe(4)
    expect(comicVineRequests).toEqual([])
  })
})
