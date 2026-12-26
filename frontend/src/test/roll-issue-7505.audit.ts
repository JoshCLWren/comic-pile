import { expect, test } from '@playwright/test'
import { installFixtures } from './rollStageFixtures'

/** A promise the test resolves to release a held browser route. */
function deferred() {
  let resolve!: () => void
  const promise = new Promise<void>((done) => { resolve = done })
  return { promise, resolve }
}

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
    const offerRequested = deferred()
    const releaseOffer = deferred()
    await page.route('**/api/v2/roll/offer', async (route) => {
      if (route.request().method() !== 'POST') return route.fallback()
      offerRequested.resolve()
      await releaseOffer.promise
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
    await offerRequested.promise
    releaseOffer.resolve()
    const result = page.getByTestId('roll-rate-stage')
    await page.getByRole('button', { name: 'Read it', exact: true }).click()
    await expect(result.getByText('Liked 3.0', { exact: true })).toBeVisible()
    const slider = result.locator('#rating-input')
    await expect(slider).toHaveValue('3.5')
    await expect(slider).not.toHaveAttribute('data-empty', 'true')
    await slider.focus()
    await page.keyboard.press('ArrowRight')
    await expect(slider).toHaveValue('4')
    await expect(result.getByText('Moves this series to the front of the queue.')).toBeVisible()
  })
}
