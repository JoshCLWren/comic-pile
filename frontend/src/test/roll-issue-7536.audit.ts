import { setTimeout as delay } from 'node:timers/promises'
import { expect, test, type Locator } from '@playwright/test'
import { openRollPage } from './rollStageFixtures'

const OFFER = '**/api/v2/roll/offer'
const OFFER_DELAY_MS = 2_000
const viewports = [{ width: 390, height: 844 }, { width: 1440, height: 900 }]

const scenes = ['First Creator', 'Second Creator'].map((displayName, index) => ({
  canonical_creator_key: `creator:${index + 1}`,
  display_name: displayName,
  average_rating: 4,
  ratings_count: 6,
  credited_roles: ['writer'],
  coverage: { status: 'complete', rated_issue_count: 6, unrated_attributed_issue_count: 0 },
  issues: Array.from({ length: 6 }, (_, entry) => ({
    issue_id: 100 + index * 10 + entry,
    issue_number: String(entry + 1),
    thread_id: 100 + index,
    thread_title: `${displayName} Comics`,
    effective_rating: 4,
    cover_url: `https://cdn.example.test/covers/${index}-${entry}.svg`,
  })),
}))

function documentBounds(target: Locator) {
  return target.evaluate((element) => {
    const { x, y, width, height } = element.getBoundingClientRect()
    return { x: x + window.scrollX, y: y + window.scrollY, width, height }
  })
}

for (const viewport of viewports) {
  test(`#7536: the Ready wall keeps prev/pause/next off screen and offers one labelled Browse the pool control at ${viewport.width}px`, async ({ page }) => {
    await page.route('https://cdn.example.test/covers/**', (route) => route.fulfill({
      contentType: 'image/svg+xml',
      body: '<svg xmlns="http://www.w3.org/2000/svg" width="200" height="300"><rect width="200" height="300" fill="#334455"/></svg>',
    }))
    await openRollPage(page, viewport, { value: 20 }, { showcase: { scenes, fallback: { issues: [] } } })
    const wall = page.getByTestId('creator-showcase-wall')
    const meta = wall.getByTestId('creator-showcase-meta')
    const die = page.getByTestId('main-die-3d')
    await expect(meta).toContainText('First Creator')

    // Approved spec v1 (issue 7496 comment 7888854041), State 1 Ready:
    // "Not on screen: ... ‹ ⏸ › controls". Issue 7536 allows "a clearly
    // labelled 'Browse the pool' control" instead. Issue 8014 adds the
    // "Show my covers" toggle so the reader can return to the default wall;
    // no other controls belong on the creator wall.
    for (const name of ['Previous creator', 'Pause slideshow', 'Play slideshow', 'Next creator']) {
      await expect(wall.getByRole('button', { name })).toHaveCount(0)
    }
    const browse = wall.getByRole('button', { name: 'Browse the pool', exact: true })
    const showMyCovers = wall.getByRole('button', { name: 'Show my covers', exact: true })
    await expect(browse).toBeVisible()
    await expect(showMyCovers).toBeVisible()
    await expect(wall.getByRole('button')).toHaveCount(2)
    await expect(die).toBeVisible()
    const browseBounds = await documentBounds(browse)
    const dieBounds = await documentBounds(die)
    expect(browseBounds.x).toBeGreaterThanOrEqual(0)
    expect(browseBounds.x + browseBounds.width).toBeLessThanOrEqual(viewport.width)

    let offers = 0
    let releaseOffer!: () => void
    const holdOffer = new Promise<void>((resolve) => { releaseOffer = resolve })
    await page.route(OFFER, async (route) => {
      if (route.request().method() === 'POST') {
        offers += 1
        // Model network latency, not browser/CI performance. The additional
        // barrier keeps the offer pending until the DOM is inspected.
        await Promise.all([delay(OFFER_DELAY_MS), holdOffer])
      }
      await route.fallback()
    })

    try {
      await browse.click()
      await expect(meta).toContainText('Second Creator')
      expect(await documentBounds(browse)).toEqual(browseBounds)
      expect(await documentBounds(die)).toEqual(dieBounds)
      expect(offers).toBe(0)

      const request = page.waitForRequest((value) =>
        value.method() === 'POST' && new URL(value.url()).pathname === '/api/v2/roll/offer',
      )
      await die.click()
      const offer = await request
      await expect(wall).toBeVisible()
      await expect(browse).toBeVisible()
      await expect(page.getByTestId('read-offer')).toBeHidden()

      releaseOffer()
      await expect(page.getByTestId('read-offer')).toBeVisible()
      await expect(wall).toBeHidden()
      expect(offers).toBe(1)
      // Measure the fetch from the page's clock; runner polling and render time
      // do not count toward the injected offer latency.
      await expect.poll(() => page.evaluate((url) => {
        const entry = performance.getEntriesByName(url, 'resource').at(-1)
        return entry instanceof PerformanceResourceTiming ? entry.responseEnd - entry.startTime : 0
      }, offer.url())).toBeGreaterThanOrEqual(OFFER_DELAY_MS)
    } finally {
      releaseOffer()
    }
  })
}
