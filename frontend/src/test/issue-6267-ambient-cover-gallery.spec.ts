/**
 * Issue #6267: signed-in sparse surfaces share one bounded ambient cover
 * exhibition. This focused Chromium check uses a deterministic showcase fixture
 * so rotation, reduced motion, cover sizing and request economy are testable
 * without seeding provider artwork.
 */
import { expect } from '@playwright/test'
import { test } from './fixtures'

const SHOWCASE_PATH = '/api/v2/creatorShowcases'

const fixture = {
  scenes: [
    {
      kind: 'creator',
      creator_key: 'creator:100',
      creator_name: 'Writer One',
      average_rating: 4.4,
      rated_sample_count: 5,
      sample_is_partial: false,
      issues: [
        {
          issue_id: 1,
          thread_id: 10,
          series_title: 'Series A',
          issue_number: '1',
          cover_image_url:
            'https://comicvine.gamespot.com/a/uploads/original/0/series-a-1.jpg',
          rating: 4.8,
        },
      ],
    },
    {
      kind: 'creator',
      creator_key: 'creator:200',
      creator_name: 'Penciler Two',
      average_rating: 3.5,
      rated_sample_count: 1,
      sample_is_partial: true,
      issues: [
        {
          issue_id: 2,
          thread_id: 11,
          series_title: 'Series B',
          issue_number: '2',
          cover_image_url:
            'https://comicvine.gamespot.com/a/uploads/original/0/series-b-2.jpg',
          rating: 3.5,
        },
      ],
    },
  ],
  coverage_note: null,
}

// 1×1 transparent PNG: the spec asserts the provider CDN URL and bounded
// loading, not remote artwork availability.
const COVER_PNG = Buffer.from(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==',
  'base64',
)

test.describe('Ambient cover gallery (#6267)', () => {
  test.beforeEach(async ({ page }) => {
    await page.route(`**${SHOWCASE_PATH}`, async (route) => {
      await route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(fixture) })
    })
    await page.route('https://comicvine.gamespot.com/**', async (route) => {
      await route.fulfill({ status: 200, contentType: 'image/png', body: COVER_PNG })
    })
  })

  test('More and Reader Stats share one bounded read with real foreground content', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await page.setViewportSize({ width: 1440, height: 900 })
    let requests = 0
    const metadata: string[] = []
    page.on('request', (request) => {
      const path = new URL(request.url()).pathname
      if (path === SHOWCASE_PATH) requests += 1
      if (path.startsWith('/api/v2/comicvine')) metadata.push(path)
    })

    await page.goto('/more')
    const gallery = page.getByTestId('ambient-gallery-strip')
    await expect(gallery).toBeVisible()
    // The opening scene intentionally varies between fresh visits; step to the
    // known creator rather than depending on the time bucket.
    if (!(await gallery.textContent())?.includes('Writer One')) {
      await gallery.getByRole('button', { name: 'Next cover scene' }).click()
    }
    await expect(gallery).toContainText('Writer One')
    await expect(gallery).toContainText('4.4 / 5 average')
    await expect(gallery).toContainText('5 rated issues')
    await expect(gallery).toContainText('Series A #1')
    await expect(gallery).toContainText('4.8 / 5')
    const cover = gallery.locator('img').first()
    await expect(cover).toHaveAttribute('src', /scale_small/)
    await expect(cover).toHaveAttribute('alt', '')
    await expect(gallery.locator('.ambient-gallery__art')).toHaveAttribute('aria-hidden', 'true')
    await expect(gallery.locator('.ambient-gallery__art a, .ambient-gallery__art button')).toHaveCount(0)
    expect(
      await gallery.evaluate((element) => element.scrollWidth <= element.clientWidth + 1),
      'gallery stays inside its column',
    ).toBe(true)

    await gallery.getByRole('button', { name: 'Next cover scene' }).click()
    await expect(gallery).toContainText('Penciler Two')
    await expect(gallery).toContainText('small sample')

    await page.goto('/reader-stats')
    await expect(page.getByTestId('ambient-gallery-strip')).toBeVisible()
    expect(requests, 'bounded one sample request per surface load').toBeLessThanOrEqual(2)
    expect(metadata, 'no decorative Comic Vine metadata calls').toEqual([])
  })

  test('Roll idle art stays behind the die and out of the phone layout', async ({
    authenticatedWithThreadsPage: page,
  }) => {
    await page.setViewportSize({ width: 1440, height: 900 })
    await page.goto('/')
    await expect(page.getByTestId('roll-workspace')).toBeVisible()
    const gallery = page.getByTestId('ambient-gallery-background')
    await expect(gallery).toBeVisible()
    await expect(gallery.locator('.ambient-gallery__art')).toHaveAttribute('aria-hidden', 'true')
    expect(
      await gallery.locator('.ambient-gallery__art').evaluate((element) => getComputedStyle(element).pointerEvents),
      'background art is pointer-inert',
    ).toBe('none')

    // The interactive caption must not cover the comic die.
    const caption = await gallery.locator('.ambient-gallery__foreground').boundingBox()
    const die = await page.getByTestId('main-die-3d').boundingBox()
    expect(caption && die).toBeTruthy()
    if (caption && die) {
      const clear = caption.x + caption.width <= die.x
        || die.x + die.width <= caption.x
        || caption.y + caption.height <= die.y
        || die.y + die.height <= caption.y
      expect(clear, 'caption stays clear of the die').toBe(true)
    }
    expect(
      await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1),
      'desktop Roll does not scroll horizontally',
    ).toBe(true)

    // A wide-only background must not paint or download art on a phone.
    await page.setViewportSize({ width: 390, height: 844 })
    await expect(page.getByTestId('ambient-gallery-background')).toHaveCount(0)
    expect(
      await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1),
      'phone Roll does not scroll horizontally',
    ).toBe(true)
  })

  test('reduced motion starts paused and phones render fewer covers', async ({ authenticatedPage }) => {
    const page = authenticatedPage
    await page.emulateMedia({ reducedMotion: 'reduce' })
    await page.setViewportSize({ width: 390, height: 844 })
    await page.goto('/more')
    const gallery = page.getByTestId('ambient-gallery-strip')
    await expect(gallery.getByRole('button', { name: 'Play cover slideshow' })).toBeVisible()
    expect(await gallery.locator('img').count()).toBeLessThanOrEqual(3)
    expect(
      await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1),
      'phone More does not scroll horizontally',
    ).toBe(true)

    await page.goto('/reader-stats')
    const statsGallery = page.getByTestId('ambient-gallery-strip')
    await expect(statsGallery).toBeVisible()
    expect(await statsGallery.locator('img').count()).toBeLessThanOrEqual(3)
    expect(
      await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1),
      'phone Reader Stats does not scroll horizontally',
    ).toBe(true)
  })
})
