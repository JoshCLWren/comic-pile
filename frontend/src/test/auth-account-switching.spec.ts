import { expect, test } from '@playwright/test'
import { isObject, isString } from '../utils/runtimeChecks'

/**
 * AUTH-003: exercise the built browser app with deterministic API responses.
 * No real credentials or production writes are needed for this session-boundary
 * regression. The retired Identity Inbox is not the probe: a private, cached
 * per-account read (`/api/v2/releases` on /whats-new) verifies that switching
 * accounts neither leaks the previous account's data nor issues signed-out
 * requests. No app-wide inbox probe may return.
 */
test('account switching isolates per-account data and stops signed-out requests', async ({ page }) => {
  let account = ''
  let dataRequests = 0
  let unsignedDataRequests = 0
  let inboxRequests = 0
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
      return account
        ? respond({ id: account === 'first' ? 1 : 2, username: account, email: account + '@example.com' })
        : respond({ detail: 'Not authenticated' }, 401)
    }
    if (path === '/api/v2/auth/forgot-password') return respond({ message: 'Reset requested' })
    if (path.endsWith('/users/me/preferences')) return respond({ theme: 'classic', user_id: account === 'first' ? 1 : 2 })
    if (path.endsWith('/identity-inbox')) {
      inboxRequests += 1
      return respond({ detail: 'Not Found' }, 404)
    }
    if (path === '/api/v2/releases') {
      dataRequests += 1
      if (!account || !request.headers().authorization) unsignedDataRequests += 1
      return respond({
        releases: [{
          id: account === 'first' ? 1 : 2,
          released_at: '2026-08-11T20:00:00Z',
          category: 'Queue',
          title: account + ' private release title',
          summary: 'A private release summary for ' + account + ' only.',
          body: null,
          sort_order: 0,
          created_at: '2026-08-11T20:00:00Z',
          updated_at: '2026-08-11T20:00:00Z',
        }],
        total: 1,
        limit: 20,
        offset: 0,
      })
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
  async function openPrivateData(username: string) {
    await page.goto('/whats-new')
    await expect(page.getByText(username + ' private release title', { exact: true })).toBeVisible()
  }

  await page.goto('/login')
  await expect(page.getByLabel('Username', { exact: true })).toBeVisible()
  expect(dataRequests).toBe(0)
  await login('first')
  await openPrivateData('first')
  await page.getByRole('button', { name: 'Log out', exact: true }).click()
  await expect(page.getByLabel('Username', { exact: true })).toBeVisible()
  const beforeWrongPasswords = dataRequests
  await login('second', 'wrong-password')
  await expect(page.getByText('Incorrect username or password', { exact: true })).toBeVisible()
  await login('second', 'wrong-password')
  await expect(page.getByText('Incorrect username or password', { exact: true })).toBeVisible()
  await page.getByRole('link', { name: 'Forgot password?' }).click()
  await page.getByLabel('Email', { exact: true }).fill('second@example.com')
  await page.getByRole('button', { name: /send reset link/i }).click()
  await page.getByRole('link', { name: /back to sign in/i }).click()
  await expect(page.getByLabel('Username', { exact: true })).toBeVisible()
  expect(dataRequests).toBe(beforeWrongPasswords)
  expect(refreshRequests).toBe(0)

  await login('second')
  await openPrivateData('second')
  await expect(page.getByText('first private release title', { exact: true })).toHaveCount(0)
  await page.getByRole('button', { name: 'Log out', exact: true }).click()
  await expect(page.getByLabel('Username', { exact: true })).toBeVisible()
  await login('first')
  await openPrivateData('first')
  await expect(page.getByText('second private release title', { exact: true })).toHaveCount(0)
  expect(inboxRequests).toBe(0)
  expect(unsignedDataRequests).toBe(0)
  expect(refreshRequests).toBe(0)
  expect(crashes).toEqual([])
  await expect(page.getByRole('button', { name: 'Reload ComicPile' })).toHaveCount(0)
})
