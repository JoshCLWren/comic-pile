/**
 * Issue #6720 — shared cover rendering must not issue detached image requests.
 *
 * A test-only harness mounts the real ImageWithLoading component with fixed
 * dimensions and a large offscreen spacer. Every cover URL is intercepted with
 * a deterministic SVG, so these assertions observe *actual network requests*
 * in Chromium rather than only the `loading` attribute:
 *
 * - a default lazy mount defers distant covers until the reader scrolls;
 * - an eager DOM mount requests exactly one responsive candidate and never the
 *   redundant detached fallback preload;
 * - a `<picture>` source never downloads its unused fallback URL.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'

const NEAR = 'https://covers.example.test/near.jpg'
const EAGER_FALLBACK = 'https://covers.example.test/eager-fallback.jpg'
const EAGER_240 = 'https://covers.example.test/eager-240.jpg'
const EAGER_720 = 'https://covers.example.test/eager-720.jpg'
const RESPONSIVE_FALLBACK = 'https://covers.example.test/responsive-fallback.jpg'
const RESPONSIVE_WEBP = 'https://covers.example.test/responsive-face.webp'
const FAR_ONE = 'https://covers.example.test/far-one.jpg'
const FAR_TWO = 'https://covers.example.test/far-two.jpg'

const COVER_BODY =
  '<svg xmlns="http://www.w3.org/2000/svg" width="120" height="180">' +
  '<rect width="120" height="180" fill="#7dd3fc"/></svg>'

async function requestedCoverUrls(page: Page): Promise<string[]> {
  const requested: string[] = []
  await page.route('**/covers.example.test/**', async (route) => {
    requested.push(route.request().url())
    await route.fulfill({ status: 200, contentType: 'image/svg+xml', body: COVER_BODY })
  })
  await page.goto('/cover-loading.html', { waitUntil: 'domcontentloaded' })
  await expect(page.getByTestId('cover-near')).toBeVisible()
  return requested
}

async function naturalWidth(page: Page, testId: string): Promise<number> {
  return page.getByTestId(testId).locator('img').evaluate((image) => (image as HTMLImageElement).naturalWidth)
}

test.describe('Shared cover request ownership (#6720)', () => {
  test('offscreen lazy covers are requested only after scrolling into view', async ({ page }) => {
    const requested = await requestedCoverUrls(page)

    // The in-view cover is fetched immediately; covers behind the 8000px
    // spacer are outside Chromium's native lazy preload distance.
    await expect.poll(() => naturalWidth(page, 'cover-near')).toBe(120)
    expect(requested).toContain(NEAR)
    expect(requested).not.toContain(FAR_ONE)
    expect(requested).not.toContain(FAR_TWO)

    await page.evaluate(() => window.scrollTo(0, document.body.scrollHeight))

    await expect.poll(() => requested.includes(FAR_ONE)).toBe(true)
    await expect.poll(() => requested.includes(FAR_TWO)).toBe(true)
    await expect.poll(() => naturalWidth(page, 'cover-far-one')).toBe(120)
    await expect.poll(() => naturalWidth(page, 'cover-far-two')).toBe(120)
  })

  test('eager and responsive images do not preload their unused fallback URLs', async ({ page }) => {
    const requested = await requestedCoverUrls(page)

    // Native responsive selection chooses exactly one candidate for the eager
    // image; the detached preload used to request `src` even though the DOM
    // never selected it.
    // A `w` descriptor scales the SVG's intrinsic width by its density, so a
    // loaded 240w candidate reports naturalWidth 60 at a 120px slot. Only a
    // successful decode (nonzero width) matters here.
    await expect.poll(() => naturalWidth(page, 'cover-eager')).toBeGreaterThan(0)
    expect(requested).toContain(EAGER_240)
    expect(requested).not.toContain(EAGER_FALLBACK)
    expect(requested).not.toContain(EAGER_720)

    // Chromium supports WebP, so the <source> wins and the <img> fallback is
    // never needed. A detached preload of `src` would request it regardless.
    await expect.poll(() => naturalWidth(page, 'cover-responsive')).toBeGreaterThan(0)
    expect(requested).toContain(RESPONSIVE_WEBP)
    expect(requested).not.toContain(RESPONSIVE_FALLBACK)

    // Scrolling must not retroactively fetch either unused fallback.
    await page.evaluate(() => window.scrollTo(0, document.body.scrollHeight))
    await expect.poll(() => requested.includes(FAR_ONE)).toBe(true)
    expect(requested).not.toContain(EAGER_FALLBACK)
    expect(requested).not.toContain(RESPONSIVE_FALLBACK)
  })
})
