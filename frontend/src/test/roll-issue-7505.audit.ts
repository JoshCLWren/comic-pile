import { expect, test } from '@playwright/test'
import { installFixtures } from './rollStageFixtures'

for (const width of [390, 1440]) {
  test(`#7505: the saved liked line changes the real Roll consequence at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: width === 390 ? 844 : 900 })
    await installFixtures(page, { value: 6 })
    let liked = 4
    await page.route('**/api/v2/users/me/preferences', async (route) => {
      if (route.request().method() === 'PATCH') {
        expect(route.request().postDataJSON()).toEqual({ liked_threshold: 3 })
        liked = 3
      }
      await route.fulfill({ json: { user_id: 1, liked_threshold: liked } })
    })
    await page.route('**/api/v2/roll/offer', async (route) => {
      await page.evaluate(async () => {
        performance.mark('liked-offer-start')
        await new Promise<void>((done) => window.setTimeout(done, 2000))
        performance.mark('liked-offer-released')
      })
      await route.fallback()
    })
    await page.goto('/settings')
    const line = page.getByRole('combobox', { name: 'Liked it' })
    await expect(line).toHaveValue('4')
    await line.selectOption('3')
    await expect(line).toHaveValue('3')
    expect(liked).toBe(3)
    await page.goto('/')
    await page.getByTestId('main-die-3d').click()
    const result = page.getByTestId('roll-rate-stage')
    await expect(result.getByText('Liked 3.0', { exact: true })).toBeVisible()
    const slider = result.locator('#rating-input')
    await expect(slider).toHaveAttribute('data-empty', 'true')
    await slider.focus()
    await page.keyboard.press('ArrowRight')
    await expect(slider).toHaveValue('3.5')
    await expect(result.getByText('Moves this series to the front of the queue.')).toBeVisible()
    const delay = await page.evaluate(() => performance.measure('liked-offer-delay', 'liked-offer-start', 'liked-offer-released').duration)
    expect(delay).toBeGreaterThanOrEqual(1999)
  })
}
