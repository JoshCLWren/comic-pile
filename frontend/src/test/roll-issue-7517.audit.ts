import { expect } from '@playwright/test'
import { test } from './fixtures'
import { gateRollOffers } from './gatedRollOffers'
import { FIXTURE_COVER_URL, openRollPage } from './rollStageFixtures'

function scene(name: string, base: number) {
  return {
    canonical_creator_key: `creator:${base}`,
    display_name: name,
    average_rating: 4.5,
    ratings_count: 6,
    credited_roles: ['writer'],
    coverage: { status: 'complete', rated_issue_count: 6, unrated_attributed_issue_count: 0 },
    issues: Array.from({ length: 6 }, (_, index) => ({
      issue_id: base + index,
      issue_number: String(index + 1),
      thread_id: base,
      thread_title: name,
      effective_rating: 4.5,
      cover_url: `https://cdn.example.test/covers/${base + index}.svg`,
    })),
  }
}

for (const viewport of [{ width: 390, height: 844 }, { width: 1440, height: 900 }]) {
  test(`#7517 Roll wraps loaded scenes without another read at ${viewport.width}px`, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'no-preference' })
    await page.clock.install()
    const pages: (string | null)[] = []
    await page.route('**/covers/*.svg', async (route) => {
      await route.fulfill({
        contentType: 'image/svg+xml',
        body: '<svg xmlns="http://www.w3.org/2000/svg" width="200" height="300"><rect width="200" height="300" fill="#334455"/></svg>',
      })
    })
    await page.route('**/api/v2/creators/showcase**', async (route) => {
      const token = new URL(route.request().url()).searchParams.get('page_token')
      pages.push(token)
      await route.fulfill({ json: {
        scenes: token === 'page-two' ? [scene('Creator C', 300)] : [scene('Creator A', 100), scene('Creator B', 200)],
        fallback: { issues: [] },
        seed: 1,
        next_page_token: token === null ? 'page-two' : null,
      } })
    })
    await openRollPage(page, viewport, { value: 20 }, { coverUrl: FIXTURE_COVER_URL })
    const wall = page.getByTestId('creator-showcase-wall')
    const credit = wall.getByTestId('creator-showcase-meta')
    await expect(credit).toContainText('Creator A')
    await page.clock.fastForward(15_000)
    await expect(credit).toContainText('Creator B')
    await page.clock.fastForward(15_000)
    await expect(credit).toContainText('Creator A')
    expect(pages).toEqual([null])

    // #7536 replaced the prev/pause/next trio with one labelled browse control.
    const next = wall.getByTestId('showcase-browse')
    await next.click()
    await expect(credit).toContainText('Creator B')
    await next.click()
    await expect(credit).toContainText('Creator C')
    expect(pages).toEqual([null, 'page-two'])

    const offerGates = await gateRollOffers(page)
    const [offerGate] = offerGates
    const offer = page.waitForResponse((response) =>
      response.request().method() === 'POST' && new URL(response.url()).pathname === '/api/v2/roll/offer',
    )
    await page.locator('#main-die-3d').click()
    await offerGate.requested
    // The offer is still held: the credit must remain on Creator C while roll is pending.
    await expect(credit).toContainText('Creator C')
    offerGate.release()
    // Resume so post-response timers/RAF fire when the real fallback response arrives.
    await page.clock.resume()
    expect((await offer).ok()).toBe(true)
    await expect(page.getByTestId('read-offer')).toBeVisible()
    expect(offerGates.posts()).toBe(1)
    expect(pages).toEqual([null, 'page-two'])
  })
}
