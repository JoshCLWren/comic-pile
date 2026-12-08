/**
 * Roll header reading-mode status retirement (issue #6330).
 *
 * The session-mode mutation was retired in #4354, and #6330 removed the last
 * status chip that referenced it from the Roll header. The bootstrap payload
 * still carries `session_mode`, so these tests prove the header does not
 * resurrect the retired chip from that data. The reading-mode quiz keeps
 * separate coverage in `reading-mode-quiz.spec.ts`.
 */
import { expect, test, type Page } from '@playwright/test'
import { gotoRollPage, waitForRollPageReady } from './helpers'

async function mockRustRollReadApi(page: Page): Promise<void> {
  await page.addInitScript(() => localStorage.setItem('auth_token', 'test-access-token'))
  await page.route('**/api/**', async (route) => {
    const request = route.request()
    const path = new URL(request.url()).pathname
    const endpoint = path.split('/').at(-1)
    if (endpoint === 'me') {
      return route.fulfill({ json: {
        id: 1,
        username: 'reader',
        email: 'reader@example.test',
        preferences: { theme: 'classic' },
      } })
    }
    if (endpoint === 'refresh') {
      return route.fulfill({ json: { access_token: 'test-access-token' } })
    }
    if (endpoint === 'csrf') {
      return route.fulfill({ json: { csrf_token: 'test-csrf' } })
    }
    if (path === '/api/v2/readingSessions') {
      return route.fulfill({ json: { session_id: 1, created: false } })
    }
    if (path === '/api/v2/roll/bootstrap') {
      return route.fulfill({ json: {
      session_id: 1,
      user_id: 1,
      current_die: 6,
      manual_die: null,
      pending_thread_id: null,
      last_rolled_result: null,
      session_mode: {
        active_bandwidth: 'balanced',
        active_intent: 'explore',
        predicted_bandwidth: null,
        bandwidth_confidence: null,
        bandwidth_source: null,
        bandwidth_version: null,
        predicted_intent: null,
        intent_confidence: null,
        intent_source: null,
        intent_version: null,
        session_mode_correction_guidance: null,
      },
      active_thread: null,
      bandwidth: {
        predicted_bandwidth: null,
        active_bandwidth: 'balanced',
        confidence: null,
        source: null,
        mode_version: null,
      },
      pool_reason: 'no_series',
      rollable: [],
      snoozed_threads: [],
      snoozed_count: 0,
      last_read: null,
      } })
    }
    if (path === '/api/v2/threads') {
      return route.fulfill({ json: { threads: [], next_page_token: null, active_count: 0 } })
    }
    if (path === '/api/v2/reading-graph') {
      return route.fulfill({ json: { status: 'ok', cycles: [], invalid_edges: [] } })
    }
    if (path === '/api/v2/reading-mode') {
      return route.fulfill({ json: { bandwidth: 'balanced', intent: 'explore', source: 'manual', suggested: false } })
    }
    return route.fulfill({ json: [] })
  })
}

test.describe('reading-mode status removal (issue #6330)', () => {
  test('roll header does not render the retired reading-mode chip', async ({ page }) => {
    await mockRustRollReadApi(page)
    await gotoRollPage(page)
    await waitForRollPageReady(page)

    await expect(page.getByTestId('reading-mode-control')).toHaveCount(0)
    await expect(page.getByTestId('mode-selector-sheet')).toHaveCount(0)
  })

  test('the roll surface never writes the retired session-mode route', async ({ page }) => {
    await mockRustRollReadApi(page)
    const retiredWrites: string[] = []
    page.on('request', (request) => {
      const url = new URL(request.url())
      if (url.pathname === '/api/v1/roll/session-mode') retiredWrites.push(request.method())
    })

    await gotoRollPage(page)
    await waitForRollPageReady(page)

    expect(retiredWrites).toEqual([])
  })
})
