import { test, expect } from './auth-fixtures'

/**
 * AUTH outage recovery contract: a transient auth/me failure must surface the
 * degraded-service overlay while the session is preserved, and a successful
 * retry must restore the original route.
 *
 * Mocks are persistent (replyAlways/networkErrorAlways) because the app
 * retries auth validation on a bounded exponential backoff; one-shot replies
 * would exhaust the queue and let later retries hit the real backend, ending
 * the session under test.
 */
test.describe('Auth Outage Recovery', () => {
  const mockUser = {
    id: 1,
    username: 'testuser',
    email: 'test@example.com',
    created_at: '2023-01-01T00:00:00Z',
    last_login: '2023-01-01T00:00:00Z',
    preferences: { theme: 'classic' },
  }

  type MockChain = {
    as: (name: string) => MockChain
    replyAlways: (status: number, body?: unknown) => MockChain
  }
  type MockApi = {
    setupAuthUser: () => Promise<void>
    get: (path: string) => MockChain
    post: (path: string) => MockChain
  }

  /**
   * Mock every non-auth request the authenticated shell fires on `/` and
   * `/queue`: Queue reads (active/completed/excluded), the scoped Roll reads
   * (die-state, eligible ids, tag filters, issue cards), prefs, reading mode,
   * identity inbox and the reading graph.
   *
   * Any request left unmocked reaches the real backend with the fake token,
   * answers 401, and triggers a token refresh — which both breaks the
   * `refreshCalls` assertion and paints error UI (e.g. a second "Try again"
   * button) that collides with the degraded overlay's locators.
   */
  function mockShellRequests(mockApi: MockApi): void {
    // `mockApi` matches by path substring, so this single canonical v2
    // collection matcher covers the active, completed, excluded and stale
    // reads (all distinguished by the `collection` query parameter).
    mockApi.get('/api/v2/threads').as('threads').replyAlways(200, { threads: [], next_page_token: null })
    mockApi.get('/api/v2/reading-graph').as('readingGraph').replyAlways(200, {
      status: 'ok',
      cycles: [],
      cyclic_issue_ids: [],
      affected_lists: [],
      affected_threads: [],
      repairs: [],
      unresolved_reference_count: 0,
    })
    mockApi.get('/api/v2/auth/csrf').as('csrf').replyAlways(200, { csrf_token: 'test-csrf-token' })
    mockApi.get('/api/v2/roll/die-state').as('dieState').replyAlways(200, {
      die: 6,
      ladder: [4, 6, 8, 10, 12, 20],
      default_die: 6,
      last_roll: null,
    })
    mockApi.get('/api/v2/roll/eligible-issue-ids').as('eligibleIssueIds').replyAlways(200, { die: 6, thread_ids: [], issue_ids: [] })
    mockApi.get('/api/v2/roll/tagFilters').as('tagFilters').replyAlways(200, {
      active: false,
      include_tags: [],
      exclude_tags: [],
      include_mode: 'any',
    })
    // The Roll tag-filter bar searches the tag catalog on mount; left
    // unmocked it reaches the real backend with the fake token (401 -> a
    // refresh POST), the same failure mode as tagFilters above.
    mockApi.get('/api/v2/tags').as('tags').replyAlways(200, { tags: [] })
    mockApi.post('/api/v2/issues/cards').as('issueCards').replyAlways(200, { cards: [] })
    mockApi.get('/api/v2/users/me/preferences').as('preferences').replyAlways(200, { theme: 'classic', user_id: 1 })
    // #7799 mounts one shared cover wall on every signed-in page, so the shell
    // now reads the ambient cover pool on authenticated routes too.
    mockApi.get('/api/v2/ambientCovers').as('ambientCovers').replyAlways(200, { items: [], next_page_token: null })
    mockApi.get('/api/v2/reading-mode').as('readingMode').replyAlways(200, {
      bandwidth: null,
      intent: null,
      source: 'manual',
      suggested: false,
    })
  }

  test('transitions to unauthenticated when auth/me returns 401 after retries', async ({
    page,
    mockApi,
  }) => {
    // Start with authenticated user
    await mockApi.setupAuthUser()
    // Isolate non-auth data requests so unrelated 401s cannot trigger refresh.
    mockShellRequests(mockApi)
    await page.goto('/')
    await expect(page.getByLabel('Desktop navigation')).toBeVisible()

    // Degrade first, then make auth/me definitively unauthorized
    mockApi.get('/v2/auth/me').as('authMe').replyAlways(503, { message: 'Service unavailable' })

    // Navigate to protected route
    await page.goto('/queue')

    // Verify degraded state
    await expect(page.locator('text=Service Unavailable')).toBeVisible()
    await expect(page).toHaveURL(/\/queue/)

    // Retry now hits a definitive 401: silent refresh cannot save the
    // session, so the app must transition to unauthenticated.
    mockApi.get('/v2/auth/me').as('authMe401').replyAlways(401, { message: 'Unauthorized' })
    const sawLogin = page.waitForURL('**/login')
    await page
      .getByRole('button', { name: 'Try again' })
      .click({ timeout: 2000 })
      .catch(() => undefined)
    await sawLogin

    // Verify we're on the login page and navigation is gone
    await expect(page.locator('h1')).toContainText(/welcome/i)
    await expect(page.getByLabel('Desktop navigation')).not.toBeVisible()
  })

  test('automatic retry with exponential backoff', async ({
    page,
    mockApi,
  }) => {
    // Start with authenticated user. Wait for bootstrap auth/me to settle so
    // the ladder below is the only thing left in the mock queue (goto()
    // resolves at domcontentloaded, before React's auth validation runs).
    await mockApi.setupAuthUser()
    const bootstrapped = page.waitForResponse(
      (response) => response.url().includes('/v2/auth/me') && response.status() === 200,
    )
    await page.goto('/')
    await bootstrapped

    // Ladder: two 503s then success. Delay after failure N is
    // ~1s * 2^(N-1) (+10% jitter), so recovery lands around 3-4s —
    // measurably slower than a single fixed delay, well under 10s.
    mockApi.get('/v2/auth/me').as('authMeFirst').replyOnce(503, { message: 'Service unavailable' })
    mockApi.get('/v2/auth/me').as('authMeSecond').replyOnce(503, { message: 'Service unavailable' })
    mockApi.get('/v2/auth/me').as('authMeRecovered').replyOnce(200, mockUser)

    // Navigate to protected route and wait for recovery
    const startTime = Date.now()
    const recovered = page.waitForResponse(
      (response) => response.url().includes('/v2/auth/me') && response.status() === 200,
    )
    await page.goto('/thread/1')
    await recovered

    const endTime = Date.now()
    const totalTime = endTime - startTime

    // Verify exponential backoff took longer than simple delays
    expect(totalTime).toBeGreaterThan(2000)
    expect(totalTime).toBeLessThan(10000)

    // Verify recovery
    await expect(page.locator('text=Service Unavailable')).not.toBeVisible()
    await expect(page.getByRole('button', { name: 'Try again' })).not.toBeVisible()
    await expect(page.getByLabel('Desktop navigation')).toBeVisible()
  })
})
