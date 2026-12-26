import type { Locator, Page } from '@playwright/test'
import { expect, test } from './fixtures'
import { gateRollOffers, rollThroughHeldOffer, type RollOfferGate } from './gatedRollOffers'
import { openRollPage } from './rollStageFixtures'

/** The test holds each offer while the fake page clock moves this far. */
const OFFER_DELAY_MS = 2000

const scene = {
  canonical_creator_key: 'writer:7523', display_name: 'Stage Writer', average_rating: 4.5,
  ratings_count: 6, credited_roles: ['writer'],
  coverage: { status: 'complete', rated_issue_count: 6, unrated_attributed_issue_count: 0 },
  issues: Array.from({ length: 6 }, (_, i) => ({
    issue_id: 100 + i, issue_number: String(i + 1), thread_id: 42, thread_title: 'Wall comic',
    effective_rating: 4.5, cover_url: `https://cover.example.test/7523/${i}.svg`,
  })),
}

async function watchThrow(page: Page, trigger: Locator, offer: RollOfferGate, measurement: string) {
  // Sample the actual settled exhibit, not the backdrop, offscreen staging canvas or an empty wall.
  await expect(trigger).toBeVisible()
  await expect(trigger).toBeEnabled()
  await trigger.click({ trial: true })
  await trigger.evaluate((button, name) => {
    button.addEventListener('click', () => {
      const start = performance.now()
      let frames = 0
      let brokenFrames = 0
      let firstVisibleAt: number | undefined
      let lastVisibleAt: number | undefined
      let firstCanvas: Element | null = null
      const frame = () => {
        const die = document.querySelector('#main-die-3d')
        const result = document.querySelector('[data-testid="roll-rate-stage"]')
        if (frames && result?.getBoundingClientRect().height && !result.hasAttribute('hidden')) {
          document.documentElement.setAttribute(`data-audit-${name}`, JSON.stringify({
            duration: performance.now() - start,
            frames,
            brokenFrames,
            firstVisibleAt,
            lastVisibleAt,
          }))
          return
        }
        if (die?.getBoundingClientRect().height) {
          const now = performance.now() - start
          firstVisibleAt ??= now
          lastVisibleAt = now
          frames += 1
          const canvas = document.querySelector('[data-testid="app-cover-wall"] [data-testid="ambient-cover-canvas"]')
          const image = canvas?.querySelector('img')
          if (firstCanvas === null && canvas) firstCanvas = canvas
          if (!canvas || canvas !== firstCanvas || !canvas.getBoundingClientRect().height
            || canvas.getAttribute('data-art-ready') !== 'true'
            || !image?.complete || !image.naturalWidth) brokenFrames += 1
        }
        requestAnimationFrame(frame)
      }
      requestAnimationFrame(frame)
    }, { once: true, capture: true })
  }, measurement)
  await rollThroughHeldOffer(page, offer, OFFER_DELAY_MS, () => trigger.click())
  await expect.poll(() => page.evaluate(name =>
    document.documentElement.getAttribute(`data-audit-${name}`), measurement,
  ), {
    timeout: 20_000,
  }).not.toBeNull()
  const observation = await page.evaluate(name => {
    const raw = document.documentElement.getAttribute(`data-audit-${name}`)
    if (!raw) throw new Error('missing throw observation')
    // SAFETY: watchThrow writes these fields from its own frame-loop counters.
    const record = JSON.parse(raw) as {
      duration: number
      frames: number
      brokenFrames: number
      firstVisibleAt?: number
      lastVisibleAt?: number
    }
    return {
      duration: record.duration,
      frames: record.frames,
      broken: record.brokenFrames,
      sampledSpan: (record.lastVisibleAt ?? 0) - (record.firstVisibleAt ?? 0),
    }
  }, measurement)
  expect(observation.duration).toBeGreaterThanOrEqual(OFFER_DELAY_MS)
  // The held response alone cannot satisfy coverage: require visible samples
  // across most of the throw, with headroom for frames missed on a busy runner.
  expect(observation.frames, `${measurement}: painted sample count`).toBeGreaterThanOrEqual(10)
  expect(observation.sampledSpan, `${measurement}: sampled throw span`)
    .toBeGreaterThanOrEqual(observation.duration * 0.75)
  expect(observation.broken, `${measurement}: blank or replaced committed art`).toBe(0)
}

for (const viewport of [{ width: 390, height: 844 }, { width: 1440, height: 900 }]) {
  test(`#7523 preserves the visible cover mosaic through both throws at ${viewport.width}px`, async ({ page }) => {
    test.setTimeout(60_000)
    await page.route('**/7523/*.svg', route => route.fulfill({
      contentType: 'image/svg+xml',
      body: '<svg xmlns="http://www.w3.org/2000/svg" width="80" height="120"><rect width="80" height="120" fill="teal"/></svg>',
    }))
    await page.clock.install()
    const offers = await gateRollOffers(page, 2)
    await openRollPage(page, viewport, { value: 6 }, {
      showcase: { scenes: [scene], fallback: { issues: [] } },
      offers: [
        { threadId: 1, issueId: 10, title: 'First Wall Pick', issueNumber: '1', result: 1 },
        { threadId: 2, issueId: 20, title: 'Second Wall Pick', issueNumber: '2', result: 2, snoozedCount: 1 },
      ],
      identityByIssue: {
        10: { threadId: 1, title: 'First Wall Pick', comicVineIssueId: '752301' },
        20: { threadId: 2, title: 'Second Wall Pick', comicVineIssueId: '752302' },
      },
    })
    await expect(page.getByTestId('ambient-cover-canvas'))
      .toHaveAttribute('data-art-ready', 'true')
    await watchThrow(page, page.getByTestId('main-die-3d'), offers[0], 'first-throw')
    const header = page.getByTestId('comic-header-title')
    const manage = page.getByRole('button', { name: 'Manage', exact: true })
    await expect(header).toContainText('First Wall Pick')
    await manage.click()
    await expect(page.getByRole('menuitem', { name: 'ComicVine #752301' })).toBeVisible()
    await page.keyboard.press('Escape')
    await watchThrow(page, page.getByTestId('reroll-offer'), offers[1], 'reroll')
    await expect(header).toContainText('Second Wall Pick')
    await manage.click()
    await expect(page.getByRole('menuitem', { name: 'ComicVine #752302' })).toBeVisible()
    await expect(page.getByRole('menuitem', { name: 'ComicVine #752301' })).toHaveCount(0)
    expect(offers.posts()).toBe(2)
  })
}
