/**
 * #7805 browser audit: source attribution stays visible and readable at the
 * rendered-audit phone and desktop viewports.
 */
import { expect, test } from './fixtures'

test('#7805 ComicVine credit is visible on Queue', async ({ authenticatedPage: page }) => {
  await page.goto('/queue', { waitUntil: 'domcontentloaded' })

  const credit = page.getByTestId('data-source-credit')
  await expect(credit).toBeVisible()
  await expect(credit).toHaveText('Data from ComicVine')
  await expect(credit.getByRole('link', { name: 'ComicVine' })).toHaveAttribute(
    'href',
    'https://comicvine.gamespot.com',
  )

  const viewport = await page.evaluate(() => ({
    width: document.documentElement.scrollWidth,
    viewport: window.innerWidth,
  }))
  expect(viewport.width).toBeLessThanOrEqual(viewport.viewport)
})
