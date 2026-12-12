import { expect, test } from '@playwright/test'

test('debug list requests', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('auth_token', 'debug-token'))
  await page.route('**/api/**', async (route) => {
    const request = route.request()
    const path = new URL(request.url()).pathname
    console.log('ROUTE', request.method(), path)
    const json = (body: unknown) => route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(body) })
    if (path.endsWith('/auth/me')) return json({ id: 1, username: 'debug', email: 'd@e.invalid', is_admin: false })
    if (path.endsWith('/auth/csrf')) return json({ csrf_token: 'x' })
    if (path.endsWith('/auth/refresh')) return json({ access_token: 'debug-token', refresh_token: 'y' })
    if (path.endsWith('/reading-lists')) return json([])
    return json({})
  })
  page.on('request', (request) => {
    const u = new URL(request.url())
    if (u.pathname.includes('/api/')) console.log('REQ', request.method(), u.pathname, request.headerValue('referer'))
  })
  await page.goto('/reading-lists', { waitUntil: 'domcontentloaded' })
  await page.waitForTimeout(2000)
  await expect(page.getByText(/No saved Reading Lists yet/)).toBeVisible()
})
