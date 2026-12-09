import { expect, test } from '@playwright/test'
import { isObject, isString } from '../utils/runtimeChecks'

// Exercise the built browser app with deterministic API responses. No real
// credentials or production writes are needed for this session-boundary
// regression. #6205 retired the Identity Inbox: the account-isolation probe
// now watches a canonical personal-data read (the scoped Roll die-state
// read, which fires on every authenticated Roll mount) and asserts the
// retired inbox endpoint is never requested at all.
test('account switching isolates personal reads and never requests the retired inbox', async ({ page }) => {
  let account = ''
  let preferencesRequests = 0
  let unsignedPreferencesRequests = 0
  let wrongAccountPreferencesRequests = 0
  let retiredInboxRequests = 0
  let refreshRequests = 0
  const crashes: string[] = []
  page.on('pageerror', error => crashes.push(error.message))
  await page.route('**/api/**', async route => {
    const request = route.request()
    const path = new URL(request.url()).pathname
    const respond = (body: unknown, status = 200) => route.fulfill({ status, json: body })
    if (path === '/api/v2/auth/csrf') return respond({ csrf_token: 'test-csrf' })
    if (path === '/api/v2/auth/login') {
      const credentials: unknown = request.postDataJSON()
      if (!isObject(credentials) || !isString(credentials.username) || !isString(credentials.password)) {
        throw new Error('Login request must contain a username and password')
      }
      if (credentials.password !== 'correct-password') {
        return respond({ detail: 'Incorrect username or password' }, 401)
      }
      account = credentials.username
      return respond({ access_token: account + '-token', token_type: 'bearer' })
    }
    if (path === '/api/v2/auth/logout') { account = ''; return respond({}) }
    if (path === '/api/v2/auth/refresh') {
      refreshRequests += 1
      return respond({ detail: 'Missing refresh token' }, 401)
    }
    if (path === '/api/v2/auth/me') {
      return account ? respond({ id: account === 'first' ? 1 : 2, username: account, email: account + '@example.com' })
        : respond({ detail: 'Not authenticated' }, 401)
    }
    if (path === '/api/v2/auth/forgot-password') return respond({ message: 'Reset requested' })
    if (path.includes('/identity-inbox')) {
      retiredInboxRequests += 1
      return respond({ detail: 'Not found' }, 404)
    }
    if (path.endsWith('/roll/die-state')) {
      preferencesRequests += 1
      const authorization = request.headers().authorization
      if (!account || !authorization) unsignedPreferencesRequests += 1
      else if (authorization !== 'Bearer ' + account + '-token') wrongAccountPreferencesRequests += 1
      return respond({ die: 6, ladder: [2, 4, 6, 8, 10, 12, 20], default_die: 6, last_roll: null })
    }
    if (path.endsWith('/roll/die-state')) return respond({
      die: 6, ladder: [2, 4, 6, 8, 10, 12, 20], default_die: 6, last_roll: null,
    })
    if (path.endsWith('/roll/eligible-issue-ids')) return respond({
      die: 6, thread_ids: [], issue_ids: [], pool_reason: 'no_series',
    })
    if (path.endsWith('/issues/cards')) return respond({ items: [] })
    if (path.endsWith('/releases')) return respond({ releases: [], total: 0 })
    if (path.endsWith('/reading-graph')) return respond({ status: 'ok', cycles: [], repairs: [] })
    if (path.endsWith('/reading-mode')) return respond({ bandwidth: null, intent: null, source: 'manual', suggested: false })
    if (path.endsWith('/threads')) return respond({ threads: [], next_page_token: null, active_count: 0, filtered_count: 0 })
    return respond({})
  })

  async function login(username: string, password = 'correct-password') {
    await page.getByLabel('Username', { exact: true }).fill(username)
    await page.getByLabel('Password', { exact: true }).fill(password)
    await page.getByRole('button', { name: 'Sign In', exact: true }).click()
  }
  async function openQueue(username: string) {
    const nav = page.getByLabel('Desktop navigation')
    await expect(nav).toBeVisible()
    // The nav re-renders on auth refresh; a synthetic click avoids Playwright
    // retrying an actionable click against a detached link node.
    await nav.getByRole('link', { name: 'Queue page' }).first().dispatchEvent('click')
    await expect(page).toHaveURL(/\/queue/)
    await expect(nav.getByText(username, { exact: true })).toBeVisible()
  }

  await page.goto('/login')
  await expect(page.getByLabel('Username', { exact: true })).toBeVisible()
  expect(preferencesRequests).toBe(0)
  await login('first')
  await openQueue('first')
  expect(preferencesRequests).toBeGreaterThan(0)
  await page.getByRole('button', { name: 'Log out', exact: true }).click()
  await expect(page.getByLabel('Username', { exact: true })).toBeVisible()
  const beforeWrongPasswords = preferencesRequests
  await login('second', 'wrong-password')
  await expect(page.getByText('Incorrect username or password', { exact: true })).toBeVisible()
  await login('second', 'wrong-password')
  await expect(page.getByText('Incorrect username or password', { exact: true })).toBeVisible()
  await page.getByRole('link', { name: 'Forgot password?' }).click()
  await page.getByLabel('Email', { exact: true }).fill('second@example.com')
  await page.getByRole('button', { name: /send reset link/i }).click()
  await page.getByRole('link', { name: /back to sign in/i }).click()
  await expect(page.getByLabel('Username', { exact: true })).toBeVisible()
  expect(preferencesRequests).toBe(beforeWrongPasswords)
  expect(refreshRequests).toBe(0)

  await login('second')
  await openQueue('second')
  await page.getByRole('button', { name: 'Log out', exact: true }).click()
  await expect(page.getByLabel('Username', { exact: true })).toBeVisible()
  await login('first')
  await openQueue('first')
  expect(unsignedPreferencesRequests).toBe(0)
  expect(wrongAccountPreferencesRequests).toBe(0)
  expect(retiredInboxRequests).toBe(0)
  expect(crashes).toEqual([])
  await expect(page.getByRole('button', { name: 'Reload ComicPile' })).toHaveCount(0)
})
