import { expect, test, type Locator, type Page } from '@playwright/test'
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

const ambientPool = {
  items: Array.from({ length: 6 }, (_, index) => ({
    issue_id: 900 + index,
    image_url: `https://cdn.example.test/default/${index}.svg`,
  })),
  next_page_token: null,
}

function documentBounds(target: Locator) {
  return target.evaluate((element) => {
    const { x, y, width, height } = element.getBoundingClientRect()
    return { x: x + window.scrollX, y: y + window.scrollY, width, height }
  })
}

function overlap(a: { x: number; y: number; width: number; height: number }, b: { x: number; y: number; width: number; height: number }) {
  return a.x < b.x + b.width && a.x + a.width > b.x && a.y < b.y + b.height && a.y + a.height > b.y
}

async function paintedUrls(page: Page): Promise<string[]> {
  return page.evaluate(() =>
    Array.from(document.querySelectorAll('[data-testid="ambient-cover-tile"] img'))
      .map((img) => img.getAttribute('src') ?? '')
      .filter(Boolean),
  )
}

for (const viewport of viewports) {
  test(`#7536/#8014: the Ready wall offers Browse and a single Show my covers toggle at ${viewport.width}px`, async ({ page }) => {
    let holdSecondCreator = false
    let holdFirstCreatorRestore = false
    let releaseSecondCreator!: () => void
    let releaseFirstCreatorRestore!: () => void
    const secondCreatorGate = new Promise<void>((resolve) => { releaseSecondCreator = resolve })
    const firstCreatorRestoreGate = new Promise<void>((resolve) => { releaseFirstCreatorRestore = resolve })

    await page.route('https://cdn.example.test/**', async (route) => {
      const url = route.request().url()
      if (holdSecondCreator && url.includes('/covers/1-')) {
        await secondCreatorGate
      }
      if (holdFirstCreatorRestore && url.includes('/covers/0-')) {
        await firstCreatorRestoreGate
      }
      await route.fulfill({
        contentType: 'image/svg+xml',
        body: `<svg xmlns="http://www.w3.org/2000/svg" width="200" height="300"><rect width="200" height="300" fill="#334455"/><text x="10" y="20" font-size="10" fill="#fff">${url.split('/').slice(-2).join('/')}</text></svg>`,
      })
    })

    await page.clock.install()
    await openRollPage(page, viewport, { value: 20 }, { showcase: { scenes, fallback: { issues: [] } }, ambientPool })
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
    const showMyCoversBounds = await documentBounds(showMyCovers)
    const dieBounds = await documentBounds(die)
    const candidates = page.getByTestId('roll-candidates-trigger')
    await expect(candidates).toBeVisible()
    const candidatesBounds = await documentBounds(candidates)
    for (const box of [browseBounds, showMyCoversBounds]) {
      expect(box.x).toBeGreaterThanOrEqual(0)
      expect(box.y).toBeGreaterThanOrEqual(0)
      expect(box.x + box.width).toBeLessThanOrEqual(viewport.width)
      expect(box.y + box.height).toBeLessThanOrEqual(viewport.height)
      expect(box.width).toBeGreaterThanOrEqual(44)
      expect(box.height).toBeGreaterThanOrEqual(44)
      expect(overlap(box, dieBounds)).toBe(false)
      expect(overlap(box, candidatesBounds)).toBe(false)
    }

    const creatorUrls = await paintedUrls(page)
    expect(creatorUrls.length).toBeGreaterThan(0)
    expect(creatorUrls.every((src) => src.includes('/covers/0-'))).toBe(true)

    // Pending creator change: browse to Second Creator but delay its decode.
    holdSecondCreator = true
    await browse.click()
    await expect(meta).toContainText('First Creator')
    expect(await documentBounds(browse)).toEqual(browseBounds)
    expect(await documentBounds(die)).toEqual(dieBounds)

    // Clear to default covers while that change is pending.
    await showMyCovers.click()
    await expect(meta).toHaveCount(0)
    await expect(showMyCovers).toHaveAttribute('aria-pressed', 'true')
    await expect.poll(async () => paintedUrls(page)).not.toHaveLength(0)
    const defaultUrls = await paintedUrls(page)
    expect(defaultUrls.every((src) => src.includes('/default/'))).toBe(true)
    expect(defaultUrls.some((src) => src.includes('/covers/'))).toBe(false)

    // Release the stale creator decode; default wall must remain.
    const staleCoverResponse = page.waitForResponse((response) =>
      response.url().includes('/covers/1-'),
    )
    releaseSecondCreator()
    await staleCoverResponse
    await expect(meta).toHaveCount(0)
    await expect(page.getByTestId('creator-exhibit-staging')).toHaveCount(0)
    await expect.poll(async () => {
      const urls = await paintedUrls(page)
      return urls.length > 0 && urls.every((src) => src.includes('/default/'))
    }).toBe(true)

    // Restore creator art, but delay the decode: reader wall stays until ready.
    holdFirstCreatorRestore = true
    await showMyCovers.click()
    await expect(showMyCovers).toHaveAttribute('aria-pressed', 'true')
    await expect(meta).toHaveCount(0)
    const duringRestore = await paintedUrls(page)
    expect(duringRestore.length).toBeGreaterThan(0)
    expect(duringRestore.every((src) => src.includes('/default/'))).toBe(true)

    releaseFirstCreatorRestore()
    await expect(meta).toContainText('First Creator')
    await expect(showMyCovers).toHaveAttribute('aria-pressed', 'false')
    await expect.poll(async () => paintedUrls(page)).not.toHaveLength(0)
    const restoredUrls = await paintedUrls(page)
    expect(restoredUrls.every((src) => src.includes('/covers/0-'))).toBe(true)
    expect(restoredUrls.some((src) => src.includes('/default/'))).toBe(false)

    // The offer stays pending until the test has inspected the DOM.
    const offers = await gateRollOffers(page)

    try {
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
      await expect(showMyCovers).toBeVisible()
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
