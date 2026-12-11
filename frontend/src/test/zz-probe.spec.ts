import { test } from './fixtures'

const reader = {
  reading_list_id: 1000183,
  plan_id: 10000019,
  name: 'Ultimate Universe',
  ordering_mode: 'informational',
  progress: { total_issues: 1, read_issues: 0 },
  available_now: [{
    occurrence_id: 'o1', issue_id: 11, lane_id: 'main', display_position: 0,
    issue_number: '1', thread_id: 4, thread_title: 'Ultimate Spider-Man',
    status: 'unread', availability: 'available', blockers: [],
    source_paths: ['custom-cbl:1000183'],
  }],
  blocked_next: [],
  lanes: [{ id: 'main', name: 'Main', order: 0, issues: [{
    occurrence_id: 'o1', issue_id: 11, lane_id: 'main', display_position: 0,
    issue_number: '1', thread_id: 4, thread_title: 'Ultimate Spider-Man',
    status: 'unread', availability: 'available', blockers: [],
    source_paths: ['custom-cbl:1000183'],
  }] }],
  sources: [{ id: 1, raw_source_path: 'custom-cbl:1000183', repository: null, source_path: null,
    revision_sha: null, content_hash: null, adopted_at: null, recorded_at: '2026-12-11T00:00:00Z' }],
  release_sources: [],
  release_candidates: [],
}

test('discover plan page requests', async ({ page }) => {
  const seen: string[] = []
  page.on('request', (request) => {
    if (request.url().includes('/api/')) seen.push(`${request.method()} ${new URL(request.url()).pathname}`)
  })
  await page.addInitScript(() => localStorage.setItem('auth_token', 'synthetic-token'))
  // Playwright matches the most recently registered route first, so the
  // catch-all is installed before the specific routes.
  await page.route(/\/api\/.*/, (route) => route.fulfill({ status: 200, contentType: 'application/json', body: '{}' }))
  await page.route(/\/api\/v2\/auth\/me(?:\?|$)/, (route) => route.fulfill({
    status: 200, contentType: 'application/json',
    body: JSON.stringify({ id: 1, username: 'synthetic', email: 's@example.com', is_admin: false }),
  }))
  await page.route(/\/api\/v2\/continuity-plans\/10000019\/reader(?:\?|$)/, (route) => route.fulfill({
    status: 200, contentType: 'application/json', body: JSON.stringify(reader),
  }))
  await page.goto('/continuity-plans/10000019?relink=1')
  await page.waitForTimeout(2500)
  console.log(`SEEN:\n${[...new Set(seen)].join('\n')}`)
})
