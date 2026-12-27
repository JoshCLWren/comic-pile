import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import type { AccessTokenClaims } from '../services/authCookies'

/**
 * #7622 browser-observable boot request counts.
 *
 * Every scenario records the real `/api/v2/auth/*` traffic the built app emits.
 * The backend is stubbed at the network boundary so the counts are about the
 * client's boot decisions, not server latency.
 */
const VIEWPORTS = [
  { width: 390, height: 844 },
  { width: 1440, height: 900 },
]

const USER = { id: 7, username: 'audit-reader', email: 'audit@example.test' }
const FIXED_EPOCH_SECONDS = 1_700_000_000

interface BootOptions {
  token?: string
  hint?: string
  meStatus?: number
  refreshStatus?: number
}

/** JWT-shaped token with a past `exp`; only the client-side decode reads it. */
function expiredToken(): string {
  const encode = (value: AccessTokenClaims) => Buffer.from(JSON.stringify(value)).toString('base64url')
  return `${encode({ alg: 'none', typ: 'JWT' })}.${encode({
    sub: 'audit-reader',
    exp: FIXED_EPOCH_SECONDS - 60,
  })}.signature`
}

async function bootScenario(page: Page, options: BootOptions): Promise<void> {
  await page.addInitScript(({ token, hint }) => {
    localStorage.clear()
    if (token) localStorage.setItem('auth_token', token)
    document.cookie = 'cp_session=; Path=/; Max-Age=0'
    if (hint !== undefined) document.cookie = `cp_session=${hint}; Path=/; SameSite=Lax`
  }, { token: options.token, hint: options.hint })

  await page.route('**/api/**', route => {
    const path = new URL(route.request().url()).pathname
    if (path.endsWith('/v2/auth/me')) {
      const status = options.meStatus ?? 200
      return status === 200
        ? route.fulfill({ json: USER })
        : route.fulfill({ status, json: { detail: 'Not authenticated' } })
    }
    if (path.endsWith('/v2/auth/refresh')) {
      const status = options.refreshStatus ?? 200
      return status === 200
        ? route.fulfill({ json: { access_token: 'renewed-access', refresh_token: 'renewed-refresh' } })
        : route.fulfill({ status, json: { detail: 'Not authenticated' } })
    }
    if (path.endsWith('/v2/auth/csrf')) {
      return route.fulfill({
        json: { csrf_token: 'audit-csrf' },
        headers: { 'Set-Cookie': 'csrf_token=audit-csrf; Path=/; SameSite=Lax' },
      })
    }
    if (path.endsWith('/users/me/preferences')) {
      return route.fulfill({ json: { theme: 'classic', user_id: USER.id } })
    }
    return route.fulfill({ json: {} })
  })
}

function recordAuthTraffic(page: Page) {
  const requests: string[] = []
  const statuses: number[] = []
  page.on('request', request => {
    const path = new URL(request.url()).pathname
    if (path.startsWith('/api/v2/auth/')) requests.push(`${request.method()} ${path}`)
  })
  page.on('response', response => {
    const path = new URL(response.url()).pathname
    if (path.startsWith('/api/v2/auth/')) statuses.push(response.status())
  })
  return { requests, statuses }
}

for (const viewport of VIEWPORTS) {
  test(`#7622 audit: a cookieless visitor makes no auth request at ${viewport.width}px`, async ({ page }) => {
    await page.setViewportSize(viewport)
    await bootScenario(page, {})
    const traffic = recordAuthTraffic(page)

    await page.goto('/glossary', { waitUntil: 'domcontentloaded' })

    await expect(page.getByRole('heading', { name: /welcome back|welcome to comic pile/i })).toBeVisible()
    expect(traffic.requests).toEqual([])
  })

  test(`#7622 audit: an invalid session marker cannot strand boot or start a refresh at ${viewport.width}px`, async ({ page }) => {
    await page.setViewportSize(viewport)
    await bootScenario(page, { hint: '%' })
    const traffic = recordAuthTraffic(page)

    await page.goto('/glossary', { waitUntil: 'domcontentloaded' })

    await expect(page.getByRole('heading', { name: /welcome back|welcome to comic pile/i })).toBeVisible()
    expect(traffic.requests).toEqual([])
  })

  test(`#7622 audit: a signed-in open makes one /auth/me at ${viewport.width}px`, async ({ page }) => {
    await page.setViewportSize(viewport)
    await bootScenario(page, { token: 'audit-access-token' })
    const traffic = recordAuthTraffic(page)

    await page.goto('/glossary', { waitUntil: 'domcontentloaded' })

    await expect(page.locator('[data-authenticated-shell]')).toBeVisible()
    // The response event can arrive after the shell paints; wait for the recorded
    // status before the strict assertion, then confirm the request ledger.
    await expect.poll(() => traffic.statuses).toEqual([200])
    expect(traffic.requests).toEqual(['GET /api/v2/auth/me'])
  })

  test(`#7622 audit: an expired access token refreshes before /auth/me at ${viewport.width}px`, async ({ page }) => {
    await page.setViewportSize(viewport)
    await bootScenario(page, { token: expiredToken(), hint: '1' })
    const traffic = recordAuthTraffic(page)

    await page.goto('/glossary', { waitUntil: 'domcontentloaded' })

    await expect(page.locator('[data-authenticated-shell]')).toBeVisible()
    await expect.poll(() => traffic.statuses).toEqual([200, 200])
    expect(traffic.requests).toEqual([
      'POST /api/v2/auth/refresh',
      'GET /api/v2/auth/me',
    ])
  })

  test(`#7622 audit: a cookie-only session refreshes before /auth/me at ${viewport.width}px`, async ({ page }) => {
    await page.setViewportSize(viewport)
    await bootScenario(page, { hint: '1' })
    const traffic = recordAuthTraffic(page)

    await page.goto('/glossary', { waitUntil: 'domcontentloaded' })

    await expect(page.locator('[data-authenticated-shell]')).toBeVisible()
    await expect.poll(() => traffic.statuses).toEqual([200, 200])
    expect(traffic.requests).toEqual([
      'POST /api/v2/auth/refresh',
      'GET /api/v2/auth/me',
    ])
  })

  test(`#7622 audit: a rejected refresh is terminal at ${viewport.width}px`, async ({ page }) => {
    await page.setViewportSize(viewport)
    await bootScenario(page, { token: expiredToken(), hint: '1', refreshStatus: 401 })
    const traffic = recordAuthTraffic(page)
    await page.clock.install()

    await page.goto('/glossary', { waitUntil: 'domcontentloaded' })

    await expect(page.getByRole('heading', { name: /welcome back|welcome to comic pile/i })).toBeVisible()
    await expect.poll(() => traffic.statuses).toEqual([401])
    expect(traffic.requests).toEqual(['POST /api/v2/auth/refresh'])

    // Terminal means no retry during the full 30-second recovery window.
    await page.clock.fastForward(30_000)
    await expect(page.getByRole('heading', { name: /welcome back|welcome to comic pile/i })).toBeVisible()
    expect(traffic.requests).toEqual(['POST /api/v2/auth/refresh'])
  })
}
