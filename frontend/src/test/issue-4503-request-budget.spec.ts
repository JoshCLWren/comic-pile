/**
 * Issue #4503 (parent #4499): reading/continuity request budgets.
 *
 * These are authenticated browser/network checks against the real app shell:
 * exact HTTP method + path counts for each route's cold load. The deterministic
 * per-action matrix lives in `src/unit/continuityRequestBudget.test.tsx`; this
 * spec proves the same budgets hold in Chromium with the production build and
 * real auth. The retired identity-inbox badge is no longer part of the shell.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'

type ApiCall = { method: string; path: string; query: URLSearchParams }

function collectApiCalls(page: Page): ApiCall[] {
  const calls: ApiCall[] = []
  page.on('request', (request) => {
    const url = new URL(request.url())
    if (!url.pathname.startsWith('/api/')) return
    calls.push({ method: request.method(), path: url.pathname, query: url.searchParams })
  })
  return calls
}

function countCalls(calls: ApiCall[], method: string, path: string): number {
  return calls.filter((call) => call.method === method && call.path === path).length
}

/**
 * Wait until the expected traffic has arrived, then allow one short quiet
 * window so a duplicate request fired from a late effect still fails the
 * exact budget below instead of racing the assertion.
 */
async function settleCalls(page: Page, count: () => number, minimum = 1) {
  await expect.poll(count, { timeout: 15000 }).toBeGreaterThanOrEqual(minimum)
  await page.waitForTimeout(300)
}

test.describe('Issue #4503 route request budgets', () => {
  test('Reading Lists cold load never requests legacy crossover groups', async ({ authenticatedPage }) => {
    const page = authenticatedPage
    const calls = collectApiCalls(page)

    await page.goto('/reading-lists')
    await expect(page.getByRole('heading', { name: /^Reading Lists$/ })).toBeVisible()
    await settleCalls(page, () => countCalls(calls, 'GET', '/api/v2/reading-lists'), 1)
    expect(countCalls(calls, 'GET', '/api/v2/readingOrderGroups')).toBe(0)
    expect(countCalls(calls, 'GET', '/api/v2/threads')).toBe(0)
  })
})
