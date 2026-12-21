import { expect } from '@playwright/test'
import { test } from './fixtures'
import { installFixtures } from './rollTransitionFixtures'

const sample = {
  title: 'The Dark Knight Returns (Demo)', issue_number: '#4', next_issue_number: '#5',
  issues_remaining: 2, die_size: 6, result: 4, reading_progress: '4 of 5',
  explanation: 'A read-only example.', format: 'issue',
}

for (const viewport of [{ width: 390, height: 844 }, { width: 1440, height: 900 }]) {
  test(`reader chrome and guest demo remain distinct at ${viewport.width}px (#7531)`, async ({ page }) => {
    await page.setViewportSize(viewport)
    await page.route('**/api/v2/demo-roll', (route) => route.fulfill({ json: sample }))
    await page.goto('/')
    const tryDemo = page.getByRole('link', { name: 'Try the live demo' })
    await expect(tryDemo).toBeVisible()
    await tryDemo.click()
    await expect(page).toHaveURL(/\/demo$/)
    await expect(page.getByTestId('demo-roll-page').getByRole('heading', { name: sample.title })).toBeVisible()

    const { offers } = await installFixtures(page, { die: 20, winner: 3 })
    await page.route('**/api/v2/roll/offer', async (route) => {
      if (route.request().method() === 'POST') {
        await new Promise<void>((resolve) => setTimeout(resolve, 2000))
      }
      await route.fallback()
    })
    await page.goto('/')
    await expect(page.getByTestId('roll-stage')).toBeVisible()
    if (viewport.width === 390) {
      const more = page.getByRole('button', { name: 'More pages' })
      await more.click()
      const panel = page.getByRole('navigation', { name: 'More pages' })
      await expect(panel).toBeVisible()
      await expect(panel.locator('a[href="/demo"]')).toHaveCount(0)
      await page.keyboard.press('Escape')
      await expect(panel).toBeHidden()
    } else {
      const sidebar = page.getByRole('navigation', { name: 'Desktop navigation' })
      await expect(sidebar).toBeVisible()
      await expect(sidebar.locator('a[href="/demo"]')).toHaveCount(0)
    }

    await page.getByTestId('main-die-3d').click()
    await expect(page.getByTestId('save-and-continue')).toBeVisible({ timeout: 15000 })
    expect(offers).toEqual([{ thread_id: 3, result: 3 }])
    await expect(page.getByText(/enjoy the next adventure|read more comics\.|your collection\. new discoveries\. greater stories\./i)).toHaveCount(0)
    await expect(page.locator('a[href="/demo"]')).toHaveCount(0)
    await page.goto('/more')
    await expect(page.getByRole('heading', { name: 'More', exact: true })).toBeVisible()
    await expect(page.locator('a[href="/demo"]')).toHaveCount(0)

    // Removing the shortcut must not turn the public demo into a guest-only route.
    await page.route('**/api/v2/demo-roll', (route) => route.fulfill({ json: sample }))
    await page.goto('/demo')
    await expect(page.getByRole('heading', { name: 'Try a sample roll' })).toBeVisible()
    await expect(page.getByRole('heading', { name: sample.title })).toBeVisible()
  })
}
