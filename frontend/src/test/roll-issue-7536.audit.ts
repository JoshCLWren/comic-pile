import { setTimeout as delay } from 'node:timers/promises'
import { expect, test } from '@playwright/test'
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

for (const viewport of viewports) {
  test(`#7536: creator controls explain their actions on a delayed Roll at ${viewport.width}px`, async ({ page }) => {
    // The audit project defaults to reduced motion, which starts this slideshow paused.
    await page.emulateMedia({ reducedMotion: 'no-preference' })
    await page.route('https://cdn.example.test/covers/**', (route) => route.fulfill({
      contentType: 'image/svg+xml',
      body: '<svg xmlns="http://www.w3.org/2000/svg" width="200" height="300"><rect width="200" height="300" fill="#334455"/></svg>',
    }))
    await openRollPage(page, viewport, { value: 20 }, { showcase: { scenes, fallback: { issues: [] } } })
    const wall = page.getByTestId('creator-showcase-wall')
    const meta = wall.getByTestId('creator-showcase-meta')
    const die = page.getByTestId('main-die-3d')
    const prev = wall.getByRole('button', { name: 'Previous creator' })
    const next = wall.getByRole('button', { name: 'Next creator' })
    const toggle = wall.getByTestId('showcase-toggle')
    await expect(meta).toContainText('First Creator')
    await expect(prev.getByText('Previous creator', { exact: true })).toBeVisible()
    await expect(toggle.getByText('Pause slideshow', { exact: true })).toBeVisible()
    await expect(next.getByText('Next creator', { exact: true })).toBeVisible()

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
      const bounds = () => Promise.all([prev, toggle, next, die].map((target) => target.boundingBox()))
      const readyBounds = await bounds()
      expect(readyBounds.every((box) => box !== null)).toBe(true)
      for (const box of readyBounds.slice(0, 3)) {
        expect(box!.x).toBeGreaterThanOrEqual(0)
        expect(box!.x + box!.width).toBeLessThanOrEqual(viewport.width)
      }

      await toggle.click()
      await expect(toggle.getByText('Play slideshow', { exact: true })).toBeVisible()
      await next.click()
      await expect(meta).toContainText('Second Creator')
      await prev.click()
      await expect(meta).toContainText('First Creator')
      expect(await bounds()).toEqual(readyBounds)
      expect(offers).toBe(0)

      const request = page.waitForRequest((value) =>
        value.method() === 'POST' && new URL(value.url()).pathname === '/api/v2/roll/offer',
      )
      await die.click()
      await request
      await expect(wall).toBeVisible()
      await expect(prev).toBeVisible()
      await expect(next).toBeVisible()
      await expect(toggle.getByText('Play slideshow', { exact: true })).toBeVisible()
      await expect(page.locator('#rating-input')).toBeHidden()

      releaseOffer()
      await expect(page.locator('#rating-input')).toBeVisible()
      await expect(wall).toBeHidden()
      expect(offers).toBe(1)
    } finally {
      releaseOffer()
    }
  })
}
