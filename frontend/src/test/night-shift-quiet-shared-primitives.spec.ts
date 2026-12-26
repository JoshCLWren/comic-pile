/**
 * Night Shift A2 shared-primitive browser acceptance (#6043).
 *
 * The shared dialog cancel, modal close focus, mobile More tray hover fill and
 * rating readout are primitive-level surfaces. These assertions read computed
 * styles from a real Chromium render so a later local utility cannot quietly
 * turn a secondary action into filled chrome or reintroduce a decorative glow.
 */
import { mkdir, writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { expect, test } from './fixtures'
import { gotoQueue, waitForQueueReady } from './helpers'

const OUTPUT_DIRECTORY = join(process.cwd(), 'test-results', 'night-shift-a2-shared-primitives')
const SCREENSHOT_DIRECTORY = join(OUTPUT_DIRECTORY, 'screenshots')

/** Pin explicit Dark (#6639): these assertions read Dark resolved colors. */
async function pinDarkAppearance(page: import('@playwright/test').Page): Promise<void> {
  await page.context().addInitScript(() => {
    localStorage.setItem('comic-pile-appearance:v1', JSON.stringify({ version: 1, mode: 'dark' }))
  })
}

async function settle(page: import('@playwright/test').Page): Promise<void> {
  await page.evaluate(async () => {
    await document.fonts.ready
    await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()))
  })
}

async function background(
  page: import('@playwright/test').Page,
  locator: import('@playwright/test').Locator,
): Promise<string> {
  return locator.evaluate((element) => getComputedStyle(element).backgroundColor)
}

test.describe('Night Shift A2 shared primitives (#6043)', () => {
  test.beforeAll(async () => {
    await mkdir(SCREENSHOT_DIRECTORY, { recursive: true })
  })

  test('confirmation dialog cancel is transparent at rest and fills only on hover', async ({
    authenticatedWithThreadsPage,
  }) => {
    const page = authenticatedWithThreadsPage
    await pinDarkAppearance(page)
    await page.setViewportSize({ width: 1440, height: 900 })
    await gotoQueue(page)
    await waitForQueueReady(page)

    const firstThread = page.getByTestId('queue-thread-item').first()
    await firstThread.locator('button[aria-label="Series actions"]').click()
    // Delete Series is retired (#6742); Remove from Queue uses the same
    // shared confirmation primitive.
    await page.getByRole('menu').getByRole('menuitem', { name: /remove from my comics/i }).click()

    const dialog = page.getByRole('dialog', { name: 'Remove from My Comics' })
    await expect(dialog).toBeVisible()
    await settle(page)

    const cancel = dialog.getByRole('button', { name: 'Cancel' })
    expect(await background(page, cancel)).toBe('rgba(0, 0, 0, 0)')

    await cancel.hover()
    await expect
      .poll(() => background(page, cancel))
      .toBe('rgb(43, 51, 64)')

    // Force keyboard modality, then wrap the focus trap back to the close
    // control so its focus-visible ring is observable.
    await page.keyboard.press('Shift+Tab')
    await page.keyboard.press('Tab')
    const close = dialog.getByRole('button', { name: 'Close modal' })
    await expect(close).toBeFocused()
    const closeShadow = await close.evaluate((element) => getComputedStyle(element).boxShadow)
    expect(closeShadow).toContain('rgb(156, 219, 233)')

    await dialog.screenshot({
      path: join(SCREENSHOT_DIRECTORY, 'delete-series-dialog-1440x900.png'),
      animations: 'disabled',
    })
    await cancel.click()
    await expect(dialog).toBeHidden()

    await writeFile(
      join(OUTPUT_DIRECTORY, 'computed-styles.json'),
      `${JSON.stringify({ destructiveCancelHover: 'rgb(43, 51, 64)', closeFocusShadow: closeShadow }, null, 2)}\n`,
    )
  })

  test('mobile More tray rows use the hover role, not the resting panel surface', async ({
    authenticatedWithThreadsPage,
  }) => {
    const page = authenticatedWithThreadsPage
    await pinDarkAppearance(page)
    await page.setViewportSize({ width: 390, height: 844 })
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await page.locator('main').waitFor({ state: 'visible' })
    await settle(page)

    await page.getByRole('button', { name: 'More pages' }).click()
    const tray = page.getByRole('navigation', { name: 'More pages' })
    await expect(tray).toBeVisible()
    const link = tray.getByRole('link').first()

    expect(await background(page, link)).toBe('rgba(0, 0, 0, 0)')
    await link.hover()
    await expect.poll(() => background(page, link)).toBe('rgb(43, 51, 64)')

    await tray.screenshot({
      path: join(SCREENSHOT_DIRECTORY, 'mobile-more-tray-390x844.png'),
      animations: 'disabled',
    })
  })

  test('the rating readout has no decorative ambient glow', async ({
    authenticatedWithThreadsPage,
  }) => {
    const page = authenticatedWithThreadsPage
    await page.setViewportSize({ width: 1440, height: 900 })
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await page.locator('main').waitFor({ state: 'visible' })
    await settle(page)

    const textShadow = await page.evaluate(() => {
      for (const sheet of Array.from(document.styleSheets)) {
        let rules: CSSRuleList
        try {
          rules = sheet.cssRules
        } catch {
          continue
        }
        for (const rule of Array.from(rules)) {
          if (rule instanceof CSSStyleRule && rule.selectorText === '#rating-value') {
            return rule.style.textShadow || 'none'
          }
        }
      }
      return 'not-found'
    })

    expect(textShadow).toBe('none')
  })
})
