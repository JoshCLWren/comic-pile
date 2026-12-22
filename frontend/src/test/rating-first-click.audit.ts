import { setTimeout as delayResponse } from 'node:timers/promises'
import type { Locator } from '@playwright/test'
import { expect, test } from './fixtures'
import { openRollPage } from './rollStageFixtures'

async function pointerTarget(target: Locator, fraction: number, phone: boolean): Promise<void> {
  await target.scrollIntoViewIfNeeded()
  const bounds = await target.boundingBox()
  expect(bounds).not.toBeNull()
  if (!bounds) throw new Error('Rating hit area is missing')
  const position = { x: Math.max(1, Math.min(bounds.width - 1, bounds.width * fraction)), y: bounds.height / 2 }
  if (phone) await target.tap({ position })
  else await target.click({ position })
}

for (const viewport of [{ width: 390, height: 700 }, { width: 1440, height: 900 }]) {
  const phone = viewport.width === 390
  const expectedProject = phone ? 'chromium-ui-audit-phone' : 'chromium-ui-audit-desktop'
  test.describe(`#7751 rating at ${viewport.width}×${viewport.height}`, () => {
    test.use({ hasTouch: phone })
    test.beforeEach(async ({ page }, testInfo) => {
      test.skip(testInfo.project.name !== expectedProject, 'Each viewport runs in its matching audit project')
      await page.addInitScript(() => {
        Object.defineProperty(navigator, 'vibrate', {
          configurable: true,
          value: (duration: number) => {
            if (duration === 8) performance.mark('rating-liked-line-haptic')
            return true
          },
        })
      })
      await page.route('**/api/v2/roll/offer', async (route) => {
        if (route.request().method() === 'POST') await delayResponse(2000)
        await route.fallback()
      })
      await openRollPage(page, viewport)
      await page.getByTestId('main-die-3d').click()
      await page.getByRole('button', { name: 'Read it', exact: true }).click()
      const save = page.getByTestId('save-and-continue')
      await expect(save).toBeVisible({ timeout: 15000 })
      // The rating starts at the prediction floor, never empty (#7751).
      await expect(save).toBeEnabled()
      await expect(page.getByTestId('rating-empty-prompt')).toHaveCount(0)
      await expect(page.locator('#rating-value')).toHaveText('3.5')
      await expect(page.locator('#rating-input')).toHaveValue('3.5')
      await expect(page.locator('#rating-input')).not.toHaveAttribute('aria-valuetext', 'No rating yet')
    })

    const positions = phone
      ? [[0, '0.5'], [0.25, '1.5'], [0.45, '2.5'], [0.65, '3.5'], [1, '5.0']] as const
      : [[0, '0.5'], [0.2, '1.5'], [0.45, '2.5'], [0.65, '3.5'], [1, '5.0']] as const
    for (const [fraction, expected] of positions) {
      test(`one ${phone ? 'tap' : 'click'} picks ${expected} and keeps Save enabled`, async ({ page }) => {
        const slider = page.locator('#rating-input')
        const target = phone ? page.getByTestId('phone-rating-stars') : slider
        await pointerTarget(target, fraction, phone)
        await expect(page.locator('#rating-value')).toHaveText(expected)
        await expect(page.getByTestId('save-and-continue')).toBeEnabled()
        await expect(page.getByTestId('rating-empty-prompt')).toHaveCount(0)
        await expect(slider).not.toHaveAttribute('aria-valuetext', 'No rating yet')
        expect(await page.evaluate(() => performance.getEntriesByName('rating-liked-line-haptic').length)).toBe(0)
      })
    }

    test('a pointer click at the liked line picks it and fires the haptic', async ({ page }) => {
      const slider = page.locator('#rating-input')
      const target = phone ? page.getByTestId('phone-rating-stars') : slider
      const box = await target.boundingBox()
      expect(box).not.toBeNull()
      if (!box) throw new Error('Rating hit area is missing')
      // The actual fixture's liked line is 4.
      const liked = phone ? 0.75 : (10 + (box.width - 20) * (4 - 0.5) / 4.5) / box.width
      await pointerTarget(target, liked, phone)
      await expect(page.locator('#rating-value')).toHaveText('4.0')
      await expect(page.getByTestId('save-and-continue')).toBeEnabled()
      expect(await page.evaluate(() => performance.getEntriesByName('rating-liked-line-haptic').length)).toBe(1)
      await pointerTarget(target, 0, phone)
      await expect(page.locator('#rating-value')).toHaveText('0.5')
      await expect(page.getByTestId('save-and-continue')).toBeEnabled()
    })

    test('keyboard moves from the starting value without needing a first pick', async ({ page }) => {
      const slider = page.locator('#rating-input')
      await expect(slider).toHaveValue('3.5')
      await slider.focus()
      await expect(page.getByTestId('save-and-continue')).toBeEnabled()
      await slider.press('ArrowRight')
      await expect(page.locator('#rating-value')).toHaveText('4.0')
      await slider.press('ArrowLeft')
      await expect(page.locator('#rating-value')).toHaveText('3.5')
    })
  })
}
