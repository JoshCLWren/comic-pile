/**
 * Issue #6724: primary comic artwork outranks ambient cover galleries.
 *
 * The ambient creator mosaic is decoration: every one of its covers must stay
 * genuinely lazy and low priority, only the current scene may be requested,
 * and rotation must remain bounded. Primary Rate artwork keeps its eager,
 * browser-default priority and is never serialized behind decorative art.
 *
 * Artwork is deterministic local SVG served through intercepted routes, so the
 * spec never depends on the external provider and can delay decorative
 * responses on purpose.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import { installFixtures } from './rollTransitionFixtures'

const SHOWCASE_PATH = '**/api/v2/creators/showcase**'
const AMBIENT_ART = '**/__ambient-art/**'

function coverSvg(label: string): string {
  return `<svg xmlns="http://www.w3.org/2000/svg" width="200" height="300"><rect width="200" height="300" fill="#445566"/><text x="20" y="160" fill="white" font-size="20">${label}</text></svg>`
}

function scene(key: string, name: string, prefix: string, count = 8) {
  return {
    canonical_creator_key: key,
    display_name: name,
    average_rating: 8.4,
    ratings_count: 12,
    coverage: {
      status: 'complete',
      rated_issue_count: 12,
      unrated_attributed_issue_count: 0,
    },
    issues: Array.from({ length: count }, (_, index) => ({
      issue_id: Number(`${prefix.length}${index}`),
      issue_number: String(index + 1),
      thread_id: Number(`${prefix.length}${index}`),
      thread_title: `${name} Comic ${index + 1}`,
      effective_rating: 8,
      cover_url: `/__ambient-art/${prefix}-${index}.svg`,
    })),
  }
}

function showcaseResponse() {
  return {
    scenes: [
      scene('creator:ambient-a', 'Ambient Author A', 'scene-a'),
      scene('creator:ambient-b', 'Ambient Author B', 'scene-b'),
    ],
    fallback: { issues: [] },
  }
}

/** Ambient cover URLs observed by the browser, in request order. */
function trackAmbientRequests(page: Page): string[] {
  const urls: string[] = []
  page.on('request', (request) => {
    if (request.url().includes('/__ambient-art/')) urls.push(request.url())
  })
  return urls
}

async function renderShowcase(page: Page): Promise<void> {
  await page.route(SHOWCASE_PATH, (route) =>
    route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(showcaseResponse()) }),
  )
}

test.describe('ambient priority (#6724)', () => {
  test('marks ambient covers lazy/low priority and loads only the current scene', async ({
    authenticatedPage: page,
  }) => {
    await page.setViewportSize({ width: 1280, height: 900 })
    const requested = trackAmbientRequests(page)
    await renderShowcase(page)
    await page.route(AMBIENT_ART, (route) =>
      route.fulfill({ status: 200, contentType: 'image/svg+xml', body: coverSvg('ambient') }),
    )

    await page.goto('/more')
    const strip = page.getByTestId('creator-showcase-strip')
    await expect(strip).toBeVisible()
    await expect(strip.getByRole('link', { name: 'Ambient Author A' })).toBeVisible()

    const images = strip.locator('img')
    await expect.poll(() => images.count()).toBeGreaterThan(0)
    const attributes = await images.evaluateAll((nodes) =>
      nodes.map((node) => ({
        loading: node.getAttribute('loading'),
        fetchPriority: node.getAttribute('fetchpriority'),
      })),
    )
    expect(attributes.length).toBeGreaterThan(0)
    for (const attribute of attributes) {
      expect(attribute).toEqual({ loading: 'lazy', fetchPriority: 'low' })
    }

    // Only the visible scene's six desktop strip covers may be requested;
    // the second scene stays unmounted until rotation.
    await expect.poll(() => requested.filter((url) => url.includes('scene-a')).length).toBeGreaterThan(0)
    expect(requested.some((url) => url.includes('scene-b'))).toBe(false)
    expect(new Set(requested.filter((url) => url.includes('scene-a'))).size).toBeLessThanOrEqual(6)

    await strip.getByRole('button', { name: 'Next creator' }).click()
    await expect(strip.getByRole('link', { name: 'Ambient Author B' })).toBeVisible()
    await expect.poll(() => requested.some((url) => url.includes('scene-b'))).toBe(true)
    expect(new Set(requested.filter((url) => url.includes('scene-b'))).size).toBeLessThanOrEqual(6)

    // Phone width keeps the smaller strip limit without changing priority.
    await page.setViewportSize({ width: 390, height: 844 })
    await expect.poll(() => strip.locator('img').count()).toBeLessThanOrEqual(3)
    const phoneAttributes = await strip.locator('img').evaluateAll((nodes) =>
      nodes.map((node) => ({
        loading: node.getAttribute('loading'),
        fetchPriority: node.getAttribute('fetchpriority'),
      })),
    )
    for (const attribute of phoneAttributes) {
      expect(attribute).toEqual({ loading: 'lazy', fetchPriority: 'low' })
    }
  })

  test('reduced motion keeps the ambient scene still past the 13s rotation', async ({
    authenticatedPage: page,
  }) => {
    await page.clock.install()
    await page.emulateMedia({ reducedMotion: 'reduce' })
    const requested = trackAmbientRequests(page)
    await renderShowcase(page)
    await page.route(AMBIENT_ART, (route) =>
      route.fulfill({ status: 200, contentType: 'image/svg+xml', body: coverSvg('ambient') }),
    )

    await page.goto('/more')
    await expect(page.getByTestId('creator-showcase-strip')).toBeVisible()
    await expect.poll(() => requested.length).toBeGreaterThan(0)

    await page.clock.fastForward(26_000)
    expect(requested.some((url) => url.includes('scene-b'))).toBe(false)
  })

  test('primary Rate artwork starts promptly while decorative art is pending', async ({ page }) => {
    let releaseMedium!: () => void
    const mediumGate = new Promise<void>((resolve) => {
      releaseMedium = resolve
    })
    await installFixtures(page, {
      die: 6,
      winner: 4,
      providerCovers: true,
      mediumGate,
    })

    // A second authenticated tab keeps ambient cover responses in flight so
    // the primary surface is exercised under real decorative contention.
    const ambientPage = await page.context().newPage()
    let releaseAmbient!: () => void
    const ambientGate = new Promise<void>((resolve) => {
      releaseAmbient = resolve
    })
    let ambientRequests = 0
    try {
      await ambientPage.addInitScript(() => {
        // about:blank has no storage; only real origins may install the token.
        if (window.location.protocol !== 'http:' && window.location.protocol !== 'https:') return
        localStorage.setItem('auth_token', 'test-access-token')
      })
      await ambientPage.route(SHOWCASE_PATH, (route) =>
        route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(showcaseResponse()) }),
      )
      await ambientPage.route(AMBIENT_ART, async (route) => {
        ambientRequests += 1
        await ambientGate
        await route.fulfill({ status: 200, contentType: 'image/svg+xml', body: coverSvg('ambient') })
      })
      await ambientPage.goto('/more')
      await expect(ambientPage.getByTestId('creator-showcase-strip')).toBeVisible()
      await expect.poll(() => ambientRequests).toBeGreaterThan(0)

      const originalRequests: string[] = []
      page.on('request', (request) => {
        if (request.url().includes('/a/uploads/original/') && request.url().includes('roll-4')) {
          originalRequests.push(request.url())
        }
      })

      await page.setViewportSize({ width: 1440, height: 900 })
      await page.goto('/', { waitUntil: 'domcontentloaded' })
      await expect(page.getByTestId('main-die-3d')).toBeVisible()
      await expect(page.locator('.dice-3d[data-motion]')).toBeVisible()
      await page.getByTestId('main-die-3d').click()

      await expect(page.locator('.roll-rate-stage')).toBeVisible({ timeout: 15000 })
      const primary = page.locator('.roll-rate-art-image img')
      await expect(primary).toHaveAttribute('loading', 'eager')
      // Winning Rate art is primary: it must not inherit the ambient low hint.
      expect(await primary.getAttribute('fetchpriority')).toBeNull()

      // The warm medium response is deliberately unresolved, and ambient art
      // is still pending in the other tab: the original must still start.
      await expect.poll(() => originalRequests.length, { timeout: 5000 }).toBeGreaterThan(0)
    } finally {
      releaseMedium()
      releaseAmbient()
      await ambientPage.close()
    }
  })
})
