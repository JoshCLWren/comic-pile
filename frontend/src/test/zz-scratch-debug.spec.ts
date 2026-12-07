import { expect, test } from './fixtures'
import { createRecoveryJourneyState, availableBoundary, SYNTHETIC_SERIES } from './recoveryJourneyFixtures'
import { installRecoveryJourneyApi } from './recoveryJourneyApi'

test('commit probe', async ({ authenticatedPage: page }) => {
  const state = createRecoveryJourneyState()
  const threadId = 9001
  const issueId = 9101
  state.boundaries[threadId] = availableBoundary(threadId)
  state.comicvineIssues = [
    { comicvine_issue_id: 88002, issue_number: '3', name: 'Synthetic Story Arc', cover_date: null, store_date: null, image_url: null, site_detail_url: null },
  ]
  state.mappingPreview = {
    preview_token: 'synthetic-preview-token',
    scope: { status: 'available', scope_key: 'k', origin_issue_id: issueId, series_label: SYNTHETIC_SERIES, basis: null },
    provider_series: { id: '77001', name: SYNTHETIC_SERIES, publisher: null, start_year: null, count_of_issues: 1, site_detail_url: null, image: null },
    counts: { already_confirmed: 0, safe_exact_match: 1, needs_review_ambiguous: 0, needs_review_conflict: 0, unresolved: 0, excluded_special: 0 },
    rows: [
      { row_id: 'row-3', issue_id: issueId, issue_number: '3', title: 'Synthetic Story Arc', classification: 'safe_exact_match', thread_id: threadId, thread_title: SYNTHETIC_SERIES, current_mapping_status: 'unmapped', proposed_mapping: true, default_selected: true, metadata_refresh_required: false, reason: null },
    ],
    issued_at: 1,
    expires_at: null,
  }
  const seen: string[] = []
  page.on('request', (request) => {
    const path = new URL(request.url()).pathname
    if (path.includes('series-mapping') || path.includes('comicvine') || path.includes('reading-order-groups')) {
      seen.push(`${request.method()} ${path}`)
    }
  })
  page.on('response', (response) => {
    const path = new URL(response.url()).pathname
    if (path.includes('series-mapping')) seen.push(`resp ${response.status()} ${path}`)
  })
  await installRecoveryJourneyApi(page, state)
  await page.route('**/api/**', async (route) => {
    const path = new URL(route.request().url()).pathname
    if (route.request().method() === 'GET' && path.endsWith('/v2/threads')) {
      return route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          threads: [{ id: threadId, title: SYNTHETIC_SERIES, issues_remaining: 1, queue_position: 1, next_unread_issue_number: '3', total_issues: 1, created_at: '2026-01-01T00:00:00Z', last_activity_at: null, status: 'active', tags: [], is_blocked: false, blocking_reasons: [], comicvine_mapping: { status: 'partial', tracked_issue_count: 1, confirmed_issue_count: 0, needs_mapping_count: 1, needs_review_count: 0, metadata_missing_count: 0 } }],
          active_count: 1,
          filtered_count: 1,
          next_page_token: null,
        }),
      })
    }
    if (route.request().method() === 'GET' && path.endsWith(`/v2/threads/${threadId}/issues`)) {
      return route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ issues: [{ id: issueId, thread_id: threadId, issue_number: '3', status: 'unread' }], total_count: 1, page_size: 100, next_page_token: null }) })
    }
    return route.fallback()
  })
  await page.goto('/queue')
  await expect(page.getByRole('heading', { name: 'Queue', exact: true })).toBeVisible()
  await page.getByTestId('queue-map-series-btn').click()
  const dialog = page.getByTestId('queue-map-series-dialog')
  await expect(dialog).toBeVisible()
  await dialog.getByRole('button', { name: new RegExp(SYNTHETIC_SERIES) }).first().click()
  await expect(dialog.getByTestId('queue-map-series-preview')).toBeVisible()
  await dialog.getByTestId('queue-map-series-approve').click()
  await page.waitForTimeout(4000)
  console.log('SEEN ' + JSON.stringify(seen))
  console.log('STATE ' + JSON.stringify(state.seriesMappingCommits))
  const dialogs = await page.getByTestId('queue-map-series-dialog').count()
  const rows = await page.getByTestId('queue-thread-item').count()
  console.log('DIALOGS ' + dialogs + ' ROWS ' + rows)
  const text = dialogs > 0 ? await page.getByTestId('queue-map-series-dialog').textContent() : 'gone'
  console.log('TEXT ' + (text ?? '').slice(0, 400))
})