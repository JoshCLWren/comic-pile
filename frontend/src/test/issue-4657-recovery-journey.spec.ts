/**
 * Issue #4657 closure flow on synthetic representative fixtures.
 *
 * Every title, issue number and id below is synthetic. All `/api/**` traffic is
 * fulfilled by this spec so the journey is deterministic and never reads or
 * changes a real reader's data. Navigation, keyboard focus and router behavior
 * remain real: the flow follows the same deep links the app ships.
 */
import { expect, test, type Page, type Route } from '@playwright/test'

const LIST_ID = 4701
const THREAD_ID = 4101
const PREREQUISITE_THREAD_ID = 4102
const ARC_LOCAL_ISSUE = 9001
const OVERALL_ISSUE = 9002

interface SyntheticState {
  alias: string | null
  mappingState: string
  bulkUndoAvailable: boolean
  bulkUndone: boolean
  duplicatePreviewed: boolean
  duplicateApplied: boolean
  duplicateUndone: boolean
  cycleRejected: boolean
  reviewCommitted: boolean
  writes: string[]
}

function initialState(): SyntheticState {
  return {
    alias: null,
    mappingState: 'unmapped',
    bulkUndoAvailable: false,
    bulkUndone: false,
    duplicatePreviewed: false,
    duplicateApplied: false,
    duplicateUndone: false,
    cycleRejected: false,
    reviewCommitted: false,
    writes: [],
  }
}

function syntheticCard(issueId: number, state: SyntheticState) {
  const alias = issueId === ARC_LOCAL_ISSUE ? state.alias : '105'
  return {
    issue_id: issueId,
    thread_id: THREAD_ID,
    thread_title: 'Synthetic Series',
    issue_number: issueId === ARC_LOCAL_ISSUE ? '1' : '2',
    status: 'unread',
    rating: null,
    mapping_state: state.mappingState,
    has_confirmed_identity: state.mappingState === 'confirmed',
    comicvine_issue_id: state.mappingState === 'confirmed' ? '880109' : null,
    issue_number_alias: alias,
    provider_issue_number: issueId === ARC_LOCAL_ISSUE ? '109' : '105',
  }
}

function syntheticReader() {
  return {
    list_id: LIST_ID,
    name: 'Synthetic List',
    mode: 'strict',
    execution_mode: 'option_e',
    entries: [
      {
        id: 1,
        position: 1,
        issue_id: ARC_LOCAL_ISSUE,
        thread_id: THREAD_ID,
        series_name: 'Synthetic Series',
        issue_number: '1',
        status: 'unread',
        gate: 'none',
        skipped: false,
        is_checkpoint: false,
        availability: 'blocked',
        checkpoint_target_issue_ids: [],
        explanation: {
          is_blocked: true,
          blocking_reasons: ['Fix number alias for this issue', 'Potential duplicate issue detected'],
          blocking_dependencies: [{
            issue_id: OVERALL_ISSUE,
            thread_id: PREREQUISITE_THREAD_ID,
            thread_title: 'Synthetic Prerequisite',
            issue_number: '109',
            label: 'Reader prerequisite: waiting on Synthetic Prerequisite #109',
            list_id: null,
          }],
        },
      },
      {
        id: 2,
        position: 2,
        issue_id: OVERALL_ISSUE,
        thread_id: THREAD_ID,
        series_name: 'Synthetic Series',
        issue_number: '2',
        status: 'unread',
        gate: 'none',
        skipped: false,
        is_checkpoint: false,
        availability: 'blocked',
        checkpoint_target_issue_ids: [],
        explanation: { is_blocked: true, blocking_reasons: [], blocking_dependencies: [] },
      },
    ],
  }
}

function syntheticList() {
  return {
    id: LIST_ID,
    user_id: 9001,
    name: 'Synthetic List',
    description: 'Synthetic #4657 fixture',
    mode: 'strict',
    issue_count: 2,
    created_at: '2026-11-29T00:00:00Z',
    updated_at: '2026-11-29T00:00:00Z',
    entries: syntheticReader().entries.map((entry) => ({
      id: entry.id,
      position: entry.position,
      issue_id: entry.issue_id,
      thread_id: entry.thread_id,
      series_name: entry.series_name,
      issue_number: entry.issue_number,
      status: entry.status,
      gate: entry.gate,
      skipped: entry.skipped,
      is_checkpoint: entry.is_checkpoint,
    })),
    warnings: [],
  }
}

async function syntheticThreadResponse() {
  return {
    id: THREAD_ID,
    title: 'Synthetic Series',
    format: 'Comics',
    issues_remaining: 2,
    total_issues: 2,
    status: 'active',
    notes: '',
  }
}

function json(body: unknown, status = 200) {
  return { status, contentType: 'application/json', body: JSON.stringify(body) }
}

/** Fulfil every API call with a synthetic, owner-scoped fixture. */
async function installSyntheticApi(page: Page, state: SyntheticState): Promise<void> {
  await page.addInitScript((receipt: boolean) => {
    window.localStorage.setItem('auth_token', 'synthetic-access-token')
    if (receipt) window.localStorage.setItem('issueReadOperation:4101:77', '1')
  }, state.bulkUndoAvailable)
  await page.route('**/api/**', async (route: Route) => {
    const request = route.request()
    const path = new URL(request.url()).pathname
    const method = request.method()
    if (method !== 'GET') state.writes.push(`${method} ${path}`)

    if (path === '/api/v2/auth/me') {
      return route.fulfill(json({ id: 9001, username: 'Synthetic Reader', email: 'synthetic@example.test', preferences: {} }))
    }
    if (path === '/api/v2/auth/csrf') {
      return route.fulfill(json({ csrf_token: 'synthetic-csrf' }))
    }
    if (path === '/api/v2/reading-graph') {
      return route.fulfill(json({ status: 'ok', cycles: [], repairs: [], unresolved_reference_count: 0 }))
    }
    if (path === '/api/v2/reading-boundaries') {
      return route.fulfill(json({ evaluator: 'unavailable', threads: {} }))
    }
    if (path === '/api/v2/issues/cards' && method === 'POST') {
      const ids = ((route.request().postDataJSON() as { issue_ids?: number[] }).issue_ids ?? [])
      return route.fulfill(json({ items: ids.map((id) => syntheticCard(id, state)) }))
    }
    if (path === '/api/v2/threads') {
      return route.fulfill(json({ threads: [], next_page_token: null, active_count: 0 }))
    }
    if (path === `/api/v2/reading-lists/${LIST_ID}` && method === 'GET') {
      return route.fulfill(json(syntheticList()))
    }
    if (path === `/api/v2/reading-lists/${LIST_ID}/reader`) {
      return route.fulfill(json(syntheticReader()))
    }
    if (path === '/api/v2/reading-lists' && method === 'GET') {
      return route.fulfill(json([]))
    }
    if (path === `/api/v2/threads/${THREAD_ID}` && method === 'GET') {
      return route.fulfill(json(await syntheticThreadResponse()))
    }
    if (path === `/api/v2/threads/${THREAD_ID}/issues` && method === 'GET') {
      return route.fulfill(json({
        issues: [
          { id: ARC_LOCAL_ISSUE, issue_number: '1', status: 'unread' },
          { id: OVERALL_ISSUE, issue_number: '2', status: 'unread' },
        ],
        total_count: 2,
        next_page_token: null,
      }))
    }
    if (/^\/api\/v2\/tags\/effective\/threads\/\d+\/issues$/.test(path)) {
      return route.fulfill(json({ thread_id: THREAD_ID, issues: [] }))
    }
    if (path.includes('/tags/effective/threads/')) {
      return route.fulfill(json({
        target_type: 'Thread', target_id: THREAD_ID, direct_tags: [], effective_tags: [],
      }))
    }
    if (path === `/api/v2/issues/${ARC_LOCAL_ISSUE}` && method === 'PATCH') {
      const body = route.request().postDataJSON() as { issue_number_alias?: string | null }
      state.alias = body.issue_number_alias ?? null
      return route.fulfill(json({
        issue: syntheticCard(ARC_LOCAL_ISSUE, state),
        thread: await syntheticThreadResponse(),
        read_event_created: false,
        rating_event_created: false,
        replayed: false,
      }))
    }
    if (path === `/api/v2/comicvine/issues/${ARC_LOCAL_ISSUE}/identity` && method === 'GET') {
      return route.fulfill(json({
        candidate_mappings: [], confirmed_mappings: [], comicvine_issue_id: null,
        has_confirmed_identity: false, has_unresolved: false,
        issue_id: ARC_LOCAL_ISSUE, thread_id: THREAD_ID, thread_title: 'Synthetic Series',
      }))
    }
    if (path === '/api/v2/comicvine/search/series') {
      return route.fulfill(json({
        has_more: false,
        limit: 20,
        offset: 0,
        query: 'Synthetic Series',
        results: [{
          comicvine_volume_id: 99001,
          name: 'Synthetic Volume',
          start_year: 2020,
          issue_count: 12,
          publisher: 'Synthetic Publisher',
          image_url: null,
        }],
      }))
    }
    if (path === '/api/v2/comicvine/series/99001/issues') {
      return route.fulfill(json({
        comicvine_volume_id: 99001,
        series_name: 'Synthetic Volume',
        issues: [
          { comicvine_issue_id: 880109, issue_number: '109', name: 'Synthetic Overall 109', image_url: null },
          { comicvine_issue_id: 880105, issue_number: '105', name: 'Synthetic Overall 105', image_url: null },
        ],
      }))
    }
    if (path === `/api/v2/comicvine/issues/${ARC_LOCAL_ISSUE}/identity:confirm`) {
      state.mappingState = 'confirmed'
      return route.fulfill(json({
        candidate_mappings: [],
        confirmed_mappings: [{
          comicvine_id: '880109', confidence: 1, external_identity_id: 880109,
          provider: 'comicvine', status: 'confirmed',
        }],
        comicvine_issue_id: '880109', has_confirmed_identity: true, has_unresolved: false,
        issue_id: ARC_LOCAL_ISSUE, thread_id: THREAD_ID, thread_title: 'Synthetic Series',
      }))
    }
    if (path === '/api/v2/issue-duplicate-reconciliation/detect') {
      return route.fulfill(json({
        groups: [{
          group_key: 'synthetic-group',
          reason: 'Synthetic duplicate advisory',
          confidence: 'high',
          suggested_canonical_issue_id: ARC_LOCAL_ISSUE,
          suggested_duplicate_issue_ids: [OVERALL_ISSUE],
          evidence: [ARC_LOCAL_ISSUE, OVERALL_ISSUE].map((issueId) => ({
            issue_id: issueId, issue_number: issueId === ARC_LOCAL_ISSUE ? '1' : '2',
            thread_id: THREAD_ID, thread_title: 'Synthetic Series', status: 'unread',
            created_at: '2026-11-29T00:00:00Z', is_synthetic_placeholder_read: false,
            list_memberships: [], rating_events: [], read_events: [],
          })),
        }],
      }))
    }
    if (path === '/api/v2/issue-duplicate-reconciliation/preview' && method === 'POST') {
      state.duplicatePreviewed = true
      const evidence = (issueId: number) => ({
        issue_id: issueId, issue_number: issueId === ARC_LOCAL_ISSUE ? '1' : '2',
        thread_id: THREAD_ID, thread_title: 'Synthetic Series', status: 'unread',
        created_at: '2026-11-29T00:00:00Z', is_synthetic_placeholder_read: false,
        list_memberships: [], rating_events: [], read_events: [],
      })
      return route.fulfill(json({
        actions: [{ kind: 'safe_link', description: 'Synthetic safe link', safe: true, requires_decision: false }],
        can_apply: true,
        canonical: evidence(ARC_LOCAL_ISSUE),
        canonical_issue_id: ARC_LOCAL_ISSUE,
        duplicate_issue_ids: [OVERALL_ISSUE],
        duplicates: [evidence(OVERALL_ISSUE)],
        preview_token: 'synthetic-duplicate-preview',
        warnings: [],
      }))
    }
    if (path === '/api/v2/issue-duplicate-reconciliation/apply' && method === 'POST') {
      state.duplicateApplied = true
      return route.fulfill(json({
        canonical_issue_id: ARC_LOCAL_ISSUE, merged_issue_ids: [OVERALL_ISSUE],
        moved_event_ids: [], moved_list_entry_ids: [], moved_mapping_ids: [],
        suppressed_duplicate_issue_ids: [], undo_snapshot_id: 9501, warnings: [],
      }))
    }
    if (path === '/api/v2/issue-duplicate-reconciliation/undo' && method === 'POST') {
      state.duplicateUndone = true
      return route.fulfill(json({ reconciliation_id: 9501, undone: true, warnings: [] }))
    }
    if (path === '/api/v2/activity') {
      return route.fulfill(json({ items: [], next_page_token: null }))
    }
    if (path.startsWith('/api/v2/readingSessions')) {
      return route.fulfill(json({ sessions: [], next_page_token: null }))
    }
    if (path.includes('issue-read-operations')) console.log('SYNTHETIC BULK', method, path)
    if (path === '/api/v2/issue-read-operations/77' && method === 'GET') {
      return route.fulfill(json({
        id: 77, operation_type: 'bulk_mark_read', created_at: '2026-11-29T00:00:00Z',
        undone_at: null,
        items: [{ issue_id: ARC_LOCAL_ISSUE, thread_id: THREAD_ID, issue_number: '1', previous_status: 'unread' }],
      }))
    }
    if (path === '/api/v2/issue-read-operations/77/undo' && method === 'POST') {
      state.bulkUndone = true
      return route.fulfill(json({ skipped_issue_ids: [] }))
    }
    if (path.startsWith('/api/v2/roll/')) {
      if (path.endsWith('/bootstrap')) {
        return route.fulfill(json({ die: 4, threads: await syntheticThreadResponse(), current_issue: syntheticCard(ARC_LOCAL_ISSUE, state) }))
      }
      if (path.endsWith('/eligible-issue-ids')) {
        return route.fulfill(json({ die: 4, issue_ids: [ARC_LOCAL_ISSUE], thread_ids: [THREAD_ID] }))
      }
      if (path.endsWith('/die-state')) {
        return route.fulfill(json({ die: 4, face: 4 }))
      }
      return route.fulfill(json({ die: 4, ok: true }))
    }
    if (path === '/api/v2/reading-lists/issue-candidates') {
      return route.fulfill(json([]))
    }
    if (path === '/api/v2/seriesMappings:preview') {
      return route.fulfill(json({
        counts: {
          already_confirmed: 0, excluded_special: 0, needs_review_ambiguous: 0,
          needs_review_conflict: 0, safe_exact_match: 0, unresolved: 0,
        },
        issued_at: 1795900000,
        preview_token: 'synthetic-preview-token',
        rows: [],
        scope: { origin_issue_id: ARC_LOCAL_ISSUE, scope_key: 'synthetic-scope', series_label: 'Synthetic Series' },
      }))
    }
    if (path === '/api/v2/identity-inbox') {
      return route.fulfill(json({ items: [], limit: 50, offset: 0, total: 0 }))
    }
    if (path === '/api/v2/queue-exclusions/status:check') {
      return route.fulfill(json({ thread_ids: [] }))
    }
    if (path === `/api/v1/threads/${THREAD_ID}`) {
      return route.fulfill(json(await syntheticThreadResponse()))
    }
    if (path === `/api/v1/threads/${THREAD_ID}/connected`) {
      return route.fulfill(json([]))
    }
    if (path === `/api/v2/threads/${THREAD_ID}/creatorCredits`) {
      return route.fulfill(json({ thread_id: THREAD_ID, issues: [] }))
    }
    if (path === '/api/v2/reading-order-groups:resolveMemberships') {
      return route.fulfill(json({ groups: [], memberships: [] }))
    }
    if (path === '/api/v1/threads:getBlockingInfo') {
      return route.fulfill(json({ threads: {} }))
    }
    return route.fulfill(json(method === 'GET' ? [] : {}))
  })
}

async function openReader(page: Page): Promise<void> {
  await page.goto(`/reading-lists/${LIST_ID}?view=reader`, { waitUntil: 'domcontentloaded' })
  await expect(page.getByTestId('authored-order-conflict')).toBeVisible()
}

test('synthetic arc-local alias and exact match are reached from the Reading List', async ({ page }) => {
  const state = initialState()
  await installSyntheticApi(page, state)
  await openReader(page)

  const banner = page.getByTestId('reading-list-first-actionable')
  await expect(banner).toContainText('Fix number alias for this issue')
  await expect(banner.getByTestId('recovery-fix-number-alias')).toHaveAttribute(
    'href', `/thread/${THREAD_ID}?issue=${ARC_LOCAL_ISSUE}#issue-${ARC_LOCAL_ISSUE}`,
  )
  await expect(banner.getByTestId('recovery-map-exact-issue')).toHaveAttribute(
    'href', `/thread/${THREAD_ID}?issue=${ARC_LOCAL_ISSUE}#issue-${ARC_LOCAL_ISSUE}`,
  )

  // Keyboard, then the same deep link by pointer: arrival keeps exact identity.
  await banner.getByTestId('recovery-fix-number-alias').focus()
  await page.keyboard.press('Enter')
  await expect(page).toHaveURL(new RegExp(`/thread/${THREAD_ID}\\?issue=${ARC_LOCAL_ISSUE}`))
  await page.getByTestId(`issue-card-trigger-${ARC_LOCAL_ISSUE}`).locator('button').first().click()
  const card = page.getByTestId('comic-issue-card').filter({ hasText: 'Synthetic Series #1' }).first()
  await expect(card.getByTestId('comic-issue-edit-alias')).toBeVisible()

  await card.getByTestId('comic-issue-edit-alias').click()
  const editor = page.getByTestId('comic-issue-alias-editor')
  await expect(editor.getByRole('button', { name: 'Save alias' })).toBeVisible()
  await editor.getByRole('textbox').fill('109')
  const aliasWrite = page.waitForResponse(
    (response) => response.url().includes(`/api/v2/issues/${ARC_LOCAL_ISSUE}`) && response.request().method() === 'PATCH',
  )
  await editor.getByRole('button', { name: 'Save alias' }).click()
  await aliasWrite
  await expect(page.getByTestId('comic-issue-alias-number')).toContainText('109')
  expect(state.alias).toBe('109')

  // The shared mapping control searches provider numbering, now the overall number.
  await card.getByTestId('comic-mapping-map').click()
  const dialog = page.getByRole('dialog', { name: 'Find ComicVine Match' })
  await expect(dialog).toBeVisible()
  await dialog.getByRole('textbox').fill('Synthetic Series overall')
  await expect(dialog.getByText('Synthetic Volume', { exact: false })).toBeVisible()
  await dialog.getByRole('button').filter({ hasText: 'Synthetic Volume' }).click()
  const issueDialog = page.getByRole('dialog', { name: 'Select Issue' })
  await expect(issueDialog.getByText(/Synthetic Overall 109/)).toBeVisible()
  await issueDialog.getByRole('button').filter({ hasText: 'Synthetic Overall 109' }).click()
  await expect(page.getByRole('dialog', { name: 'Confirm Match' })).toContainText('Synthetic Overall 109')
  await page.getByRole('button', { name: 'Confirm Identity' }).click()
  await expect.poll(() => state.mappingState).toBe('confirmed')
  await page.getByRole('dialog').getByRole('button', { name: 'Close modal' }).click()
  await expect(page.getByTestId('comic-mapping-status').first()).toHaveAttribute('data-mapping-status', 'linked')
})

test('synthetic duplicate, bulk-undo and Roll eligibility recovery loop', async ({ page }) => {
  const state = initialState()
  state.bulkUndoAvailable = true
  await installSyntheticApi(page, state)
  await openReader(page)

  const banner = page.getByTestId('reading-list-first-actionable')
  await expect(banner.getByTestId('recovery-resolve-duplicate')).toHaveAttribute('href', '/duplicate-reconciliation')
  await expect(banner.getByTestId('recovery-undo-bulk-action')).toHaveAttribute('href', '/history')

  // Duplicate resolution is previewed and explicitly applied with an undo receipt.
  await banner.getByTestId('recovery-resolve-duplicate').click()
  await expect(page).toHaveURL(/\/duplicate-reconciliation$/)
  await page.getByRole('button', { name: 'Synthetic duplicate advisory' }).click()
  await page.getByRole('button', { name: 'Preview resolution' }).click()
  await expect(page.getByText('Synthetic safe link')).toBeVisible()
  await expect.poll(() => state.duplicatePreviewed).toBe(true)
  await page.getByRole('button', { name: 'Apply reconciliation' }).click()
  await expect.poll(() => state.duplicateApplied).toBe(true)
  await page.getByRole('button', { name: 'Undo #9501' }).click()
  await expect.poll(() => state.duplicateUndone).toBe(true)

  // Return to the originating list and reopen the accidental bulk completion.
  await page.goto(`/reading-lists/${LIST_ID}?view=reader`)
  await expect(page.getByTestId('reading-list-first-actionable').getByTestId('recovery-undo-bulk-action')).toBeVisible()
  await page.evaluate(() => window.localStorage.setItem('issueReadOperation:4101:77', '1'))
  console.log('SYNTHETIC RECEIPTS', await page.evaluate(() => Object.keys(localStorage).filter((key) => key.startsWith('issueReadOperation'))))
  await page.getByTestId('reading-list-first-actionable').getByTestId('recovery-undo-bulk-action').click()
  await expect(page).toHaveURL(/\/history$/)
  console.log('SYNTHETIC HISTORY RECEIPTS', await page.evaluate(() => Object.keys(localStorage).filter((key) => key.startsWith('issueReadOperation'))))
  page.on('response', async (response) => {
    if (response.url().includes('issue-read-operations')) {
      console.log('SYNTHETIC BULK RESPONSE', response.status(), (await response.body().catch(() => Buffer.from(''))).toString().slice(0, 300))
    }
  })
  page.on('pageerror', (error) => console.log('SYNTHETIC PAGEERROR', error.message.slice(0, 300)))
  page.on('console', (message) => {
    console.log('SYNTHETIC CONSOLE', message.type(), message.text().slice(0, 800))
  })
  await page.evaluate(() => window.dispatchEvent(new Event('comicpile:bulk-read-receipts-changed')))
  await page.waitForTimeout(2000)
  console.log('SYNTHETIC HISTORY DOM', await page.locator('main').count(), (await page.locator('body').innerText()).slice(0, 800))
  await expect(page.getByTestId('bulk-read-operations')).toBeVisible()
  await page.getByTestId('bulk-read-operations').getByRole('button', { name: 'Undo' }).click()
  await expect.poll(() => state.bulkUndone).toBe(true)

  // The originating surface no longer advertises the spent undo, and Roll still
  // offers the synthetic face from the scoped eligible projection.
  await page.goto(`/reading-lists/${LIST_ID}?view=reader`)
  await expect(page.getByTestId('reading-list-first-actionable')).toBeVisible()
  await expect(page.getByTestId('recovery-undo-bulk-action')).toHaveCount(0)
  await page.goto('/roll', { waitUntil: 'domcontentloaded' })
  await expect(page.getByText('Synthetic Series', { exact: false }).first()).toBeVisible()
})
