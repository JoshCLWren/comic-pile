import { test, expect } from '@playwright/test'
test('route', async ({ page }) => {
  await page.route(/\/api\/v2\/reading-lists\/\d+$/, async route => {
    console.log('BASE HANDLER', route.request().method(), route.request().url())
    await route.fallback()
  })
  await page.goto('http://localhost:8000')
})
