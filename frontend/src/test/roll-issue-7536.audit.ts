import { expect, test, type Locator } from '@playwright/test'
import { gateRollOffers } from './gatedRollOffers'
import { openRollPage } from './rollStageFixtures'

/** The test holds the offer and moves the fake page clock this far. */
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
    await page.clock.install()
    await openRollPage(page, viewport, { value: 20 }, { showcase: { scenes, fallback: { issues: [] } } })
    const wall = page.getByTestId('creator-showcase-wall')
    const meta = wall.getByTestId('creator-showcase-meta')
    const die = page.getByTestId('main-die-3d')
    await expect(meta).toContainText('First Creator')

    // Approved spec v1 (issue 7496 comment 7888854041), State 1 Ready:
    // "Not on screen: ... ‹ ⏸ › controls". Issue 7536 allows "a clearly
    // labelled 'Browse the pool' control" instead, so that is the only one.
    for (const name of ['Previous creator', 'Pause slideshow', 'Play slideshow', 'Next creator']) {
      await expect(wall.getByRole('button', { name })).toHaveCount(0)
    }
    const browse = wall.getByRole('button', { name: 'Browse the pool', exact: true })
    await expect(wall.getByRole('button')).toHaveCount(1)
    await expect(browse).toBeVisible()
    await expect(die).toBeVisible()
    const browseBounds = await documentBounds(browse)
    const dieBounds = await documentBounds(die)
    expect(browseBounds.x).toBeGreaterThanOrEqual(0)
    expect(browseBounds.x + browseBounds.width).toBeLessThanOrEqual(viewport.width)

    // The offer stays pending until the test has inspected the DOM.
    const offers = await gateRollOffers(page)

    try {
      await browse.click()
      await expect(meta).toContainText('Second Creator')
      expect(await documentBounds(browse)).toEqual(browseBounds)
      expect(await documentBounds(die)).toEqual(dieBounds)
      expect(offers.posts()).toBe(0)

      // Measure activation to the offer on the page's own (fake) clock.
      await die.evaluate((button) => {
        button.addEventListener('click', () => {
          const start = performance.now()
          const observer = new MutationObserver(() => {
            const offer = document.querySelector('[data-testid="read-offer"]')
            if (!offer || offer.getBoundingClientRect().height === 0) return
            document.documentElement.setAttribute('data-activation-to-offer-ms', String(performance.now() - start))
            observer.disconnect()
          })
          observer.observe(document.body, { childList: true, subtree: true, attributes: true })
        }, { capture: true, once: true })
      })
      await die.click()
      await offers[0].requested
      await page.clock.runFor(OFFER_DELAY_MS)
      await expect(wall).toBeVisible()
      await expect(browse).toBeVisible()
      await expect(page.getByTestId('read-offer')).toBeHidden()

      offers[0].release()
      await expect(page.getByTestId('read-offer')).toBeVisible()
      await expect(wall).toBeHidden()
      expect(offers.posts()).toBe(1)
      await expect.poll(() => page.evaluate(() =>
        document.documentElement.getAttribute('data-activation-to-offer-ms'),
      )).not.toBeNull()
      const elapsed = await page.evaluate(() => Number(
        document.documentElement.getAttribute('data-activation-to-offer-ms'),
      ))
      expect(elapsed, 'page-measured activation-to-offer includes the 2 s offer hold')
        .toBeGreaterThanOrEqual(OFFER_DELAY_MS)
    } finally {
      offers[0].release()
    }
  })
}
