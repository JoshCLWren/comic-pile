import { expect, test } from '@playwright/test'
test('smoke', async ({ page }) => {
  await page.goto('data:text/html,<h1>hi</h1>')
  await expect(page.getByRole('heading')).toHaveText('hi')
})
