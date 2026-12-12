/**
 * Issue #6037 browser evidence for the redesigned public/support surfaces.
 *
 * Guest routes only: no owned collection, identity mutation or fake account is
 * used. The cover stack is decorative geometry, not reader data. Screenshots
 * are captured at the issue's representative widths so reviewers can compare
 * actual renders rather than class names.
 */
import { mkdir } from 'node:fs/promises'
import { join } from 'node:path'
import { expect, test } from './fixtures'

const VIEWPORTS = [
  { name: 'desktop-1440', width: 1440, height: 900 },
  { name: 'tablet-1024', width: 1024, height: 768 },
  { name: 'mobile-390', width: 390, height: 844 },
  { name: 'narrow-320', width: 320, height: 568 },
] as const

const ROUTES = [
  { name: 'landing', path: '/' },
  { name: 'login', path: '/login' },
  { name: 'forgot-password', path: '/forgot-password' },
  { name: 'not-found', path: '/night-shift-6037-does-not-exist' },
] as const

const OUTPUT_DIRECTORY = join(process.cwd(), 'test-results', 'night-shift-secondary')

async function settle(page: import('@playwright/test').Page): Promise<void> {
  await page.evaluate(async () => {
    await document.fonts.ready
    await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()))
  })
}

test('public and support screens keep the Night Shift shell and one H1 at every viewport', async ({ page }) => {
  // Pin explicit Dark (#6639): these assertions are the Dark resolved palette.
  await page.context().addInitScript(() => {
    localStorage.setItem('comic-pile-appearance:v1', JSON.stringify({ version: 1, mode: 'dark' }))
  })
  await mkdir(join(OUTPUT_DIRECTORY, 'screenshots'), { recursive: true })

  for (const route of ROUTES) {
    for (const viewport of VIEWPORTS) {
      await page.setViewportSize({ width: viewport.width, height: viewport.height })
      await page.goto(route.path, { waitUntil: 'domcontentloaded' })
      await page.locator('main').waitFor({ state: 'visible' })
      await settle(page)

      await expect(page.locator('h1')).toHaveCount(1)
      await expect(page.locator('main')).toBeVisible()

      const palette = await page.evaluate(() => {
        const styles = getComputedStyle(document.documentElement)
        return {
          page: styles.getPropertyValue('--theme-bg-page').trim().toLowerCase(),
          panel: styles.getPropertyValue('--theme-bg-panel').trim().toLowerCase(),
          border: styles.getPropertyValue('--theme-border').trim().toLowerCase(),
        }
      })
      expect(palette).toEqual({
        page: '#14171d',
        panel: '#222832',
        border: '#363e4c',
      })

      await page.screenshot({
        path: join(OUTPUT_DIRECTORY, 'screenshots', `${route.name}-${viewport.name}.png`),
        fullPage: true,
        animations: 'disabled',
      })
    }
  }
})

test('the cover motif is decorative at desktop and does not crowd the phone layout', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 })
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  const stack = page.getByTestId('public-cover-stack')
  await expect(stack).toBeVisible()
  await expect(stack).toHaveAttribute('aria-hidden', 'true')

  await page.setViewportSize({ width: 390, height: 844 })
  await expect(stack).toBeHidden()
  await expect(page.getByRole('link', { name: 'Try the live demo' })).toBeVisible()
})
