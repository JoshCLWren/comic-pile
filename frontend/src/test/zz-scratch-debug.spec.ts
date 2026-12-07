import { expect, test } from '@playwright/test'
import { test as authTest } from './fixtures'

test('chain probe', async ({ page }) => {
  const marks: string[] = []
  await page.route('**/api/**', async (route) => {
    const path = new URL(route.request().url()).pathname
    if (route.request().method() === 'GET' && path.endsWith('/v2/threads')) {
      marks.push('custom:' + path)
      return route.fulfill({ json: { threads: [{ id: 9001 }], active_count: 1, next_page_token: null } })
    }
    return route.fallback()
  })
  await page.route('**/api/**', (route) => {
    marks.push('terminal:' + new URL(route.request().url()).pathname)
    return route.continue()
  })
  await page.route('**/api/**', async (route) => {
    marks.push('dispatcher:' + new URL(route.request().url()).pathname)
    return route.fallback()
  })
  await page.addInitScript(() => localStorage.setItem('auth_token', 'test-access-token'))
  await page.goto('/queue')
  await page.waitForTimeout(2500)
  console.log(JSON.stringify(marks))
  expect(marks.some((m) => m.startsWith('custom:'))).toBe(true)
})