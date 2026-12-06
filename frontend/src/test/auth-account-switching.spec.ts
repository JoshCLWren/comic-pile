import { expect, test } from '@playwright/test'
import { isObject, isString } from '../utils/runtimeChecks'

// Exercise the built browser app with deterministic API responses. No real
// credentials or production writes are needed for this session-boundary
// regression. #6205 retired the Identity Inbox: the account-isolation probe
// now watches a canonical personal-data read (preferences) and asserts the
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
    if (path.endsWith('/users/me/preferences')) {
      preferencesRequests += 1
      const authorization = request.headers().authorization
      if (!account || !authorization) unsignedPreferencesRequests += 1
      else if (authorization !== 'Bearer ' + account + '-token') wrongAccountPreferencesRequests += 1
      return respond({ theme: 'classic', user_id: account === 'first' ? 1 : 2 })
    }
    if (path.endsWith('/roll/bootstrap')) return respond({
      session_id: account === 'first' ? 1 : 2, user_id: account === 'first' ? 1 : 2,
      current_die: 6, manual_die: null, pending_thread_id: null, last_rolled_result: null,
      session_mode: {
        active_bandwidth: 'balanced', predicted_bandwidth: 'balanced',
        bandwidth_confidence: null, bandwidth_source: 'manual', bandwidth_version: null,
        active_intent: 'random', predicted_intent: 'random',
        intent_confidence: null, intent_source: 'manual', intent_version: null,
        session_mode_correction_guidance: null,
      },
      active_thread: null, roll_recovery: null,
      bandwidth: { predicted_bandwidth: 'balanced', active_bandwidth: 'balanced',
        confidence: null, source: 'manual', mode_version: null },
      rollable: [], last_read: null,
      snoozed_threads: [], snoozed_count: 0, pool_reason: 'ready',
    })
    if (path.endsWith('/threads/')) return respond({ threads: [], next_page_token: null })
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
