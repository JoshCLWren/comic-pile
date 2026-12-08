import { test, expect } from '@playwright/test'
import type { Page } from '@playwright/test'

async function getCsrf(page: Page, token: string | null): Promise<string> {
  const response = await page.request.get('/api/v2/auth/csrf', {
    headers: token ? { Authorization: `Bearer ${token}` } : undefined,
  })
  expect(response.ok()).toBeTruthy()
  const data = await response.json() as { csrf_token?: string }
  expect(data.csrf_token).toBeDefined()
  return data.csrf_token!
}

async function authHeaders(page: Page, token: string) {
  const csrf = await getCsrf(page, token)
  return {
    'Content-Type': 'application/json',
    'X-CSRF-Token': csrf,
    Authorization: `Bearer ${token}`,
  }
}

test('temp verify replacement flow with real backend', async ({ page }) => {
  // Log in as the pre-seeded user via API
  const login = await page.request.post('/api/v2/auth/login', {
    data: { username: 'seedtest', password: 'TestPass123!' },
  })
  expect(login.ok(), await login.text()).toBeTruthy()
  const token = (await login.json()) as { access_token: string }
  expect(token.access_token).toBeTruthy()

  const listId = 37

  // Create a reading plan via API so we land on a plan page where
  // CustomCBLBuilder starts closed (no initiallyOpen prop).
  const headers = await authHeaders(page, token.access_token)
  const planResp = await page.request.post('/api/v2/continuity-plans/', {
    headers,
    data: { name: 'Temp Verify Plan', ordering_mode: 'strict_sequential' },
  })
  expect(planResp.ok(), await planResp.text()).toBeTruthy()
  const planData = await planResp.json()
  const planId = planData.id
  expect(planId).toBeGreaterThan(0)

  // Set up route mocks BEFORE navigation so they intercept all requests
  await page.route('**/api/v2/cblSources*', (route) =>
    route.fulfill({
      json: {
        items: [{ id: 9001, name: 'Seed Source', source_path: 'seed.cbl', source_repository: 'shared/cbls', declared_issue_count: 1, content_hash: 'review-hash', revision_sha: 'review-revision' }],
        total: 1,
        catalog_total: 1,
      },
    }),
  )

  await page.route('**/api/v1/issue-identity/cbl/9001/adoption-preview', (route) =>
    route.fulfill({
      json: {
        source: { source_list_id: 9001, source_repository: 'shared/cbls', source_path: 'seed.cbl', content_hash: 'review-hash', revision_sha: 'review-revision' },
        total_positions: 1,
        entries: [{
          cbl_position: 0,
          cbl_entry_id: 1,
          series_name: 'Seed First Thread',
          issue_number: '1',
          series_group_id: 'seed-first-1',
          adoption_class: 'existing',
          adoption_decision: 'included_existing',
          adopted: true,
          resolved_issue_id: 90,
          resolution_status: 'resolved_exact',
        }],
        summary: {
          reused_existing_count: 1,
          missing_would_create_count: 0,
          excluded_count: 0,
          unresolved_count: 0,
          awaiting_opt_in_count: 0,
          final_adopted_count: 1,
          final_adopted_order: [0],
          reused_existing_positions: [0],
          missing_would_create_positions: [],
          excluded_positions: [],
          unresolved_positions: [],
          awaiting_opt_in_positions: [],
        },
      },
    }),
  )

  // Install auth token via init script BEFORE navigation
  await page.addInitScript((t: string) => {
    localStorage.setItem('auth_token', t)
    ;(window as Window & { __COMIC_PILE_ACCESS_TOKEN?: string }).__COMIC_PILE_ACCESS_TOKEN = t
  }, token.access_token)

  await page.goto(`/continuity-plans/${planId}`, { waitUntil: 'domcontentloaded' })
  await page.locator('#root').waitFor({ state: 'visible' })

  const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
  await builder.getByRole('button', { name: 'Create or edit custom CBL' }).click()
  await page.getByLabel('Custom CBL', { exact: true }).selectOption(String(listId))

  await builder.getByRole('button', { name: 'Replace using CBL' }).click()
  await page.getByLabel('Search global CBL sources').fill('Seed')
  await page.getByRole('button', { name: 'Find CBLs' }).click()
  await page.getByRole('button', { name: /Seed Source/ }).click()

  const review = page.getByTestId('cbl-replace-review')
  await expect(review).toBeVisible()

  await page.getByTestId('confirm-replace').click()
  await expect(builder.getByRole('status')).toContainText('Replaced this Reading List')

  const afterResp = await page.request.get(`/api/v2/reading-lists/${listId}`, { headers })
  const afterData = await afterResp.json()
  expect(afterData.entries.map((e: any) => e.issue_id)).toEqual([90])
})
