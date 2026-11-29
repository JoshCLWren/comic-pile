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
  duplicatePreviewed: boolean
  duplicateApplied: boolean
  duplicateUndone: boolean
  cycleErrorArmed: boolean
  cycleRejected: boolean
  reviewCommitted: boolean
  reviewPayload: unknown
  previewOriginId: number | null
  siblingCommit: { rows: string[]; token: string | null } | null
  writes: string[]
}

function initialState(): SyntheticState {
  return {
    alias: null,
    mappingState: 'unmapped',
    bulkUndoAvailable: false,
    duplicatePreviewed: false,
    duplicateApplied: false,
    duplicateUndone: false,
    cycleErrorArmed: false,
    cycleRejected: false,
    reviewCommitted: false,
    reviewPayload: null,
    previewOriginId: null,
    siblingCommit: null,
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
      // SAFETY: this fixture handles only the app's issue-cards POST, whose JSON body carries issue_ids.
      const ids = ((route.request().postDataJSON() as { issue_ids?: number[] }).issue_ids ?? [])
      return route.fulfill(json({ items: ids.map((id) => syntheticCard(id, state)) }))
    }
    if (path === '/api/v2/threads') {
      return route.fulfill(json({ threads: [], next_page_token: null, active_count: 0 }))
    }
    if (path === `/api/v2/reading-lists/${LIST_ID}` && method === 'GET') {
      return route.fulfill(json(syntheticList()))
    }
    if (path === `/api/v2/reading-lists/${LIST_ID}` && method === 'PUT') {
      if (state.cycleErrorArmed) {
        state.cycleRejected = true
        return route.fulfill({
          status: 422,
          contentType: 'application/json',
          body: JSON.stringify({ detail: {
            code: 'reading_list_cycle',
            message: 'Reading constraint cycle: Synthetic Series #2 → Synthetic Series #1',
            path: [{
              source_issue_id: OVERALL_ISSUE, target_issue_id: ARC_LOCAL_ISSUE,
              source_issue_name: 'Synthetic Series #2', target_issue_name: 'Synthetic Series #1',
              source_thread_id: THREAD_ID, target_thread_id: THREAD_ID,
              origin: 'strict order in Synthetic List', prerequisite_origin: null, provenance: [],
            }],
          } }),
        })
      }
      state.reviewPayload = route.request().postDataJSON()
      state.reviewCommitted = true
      return route.fulfill(json(syntheticList()))
    }
    if (path === '/api/v1/issue-identity/cbl-sources') {
      return route.fulfill(json([{
        id: 9001, name: 'Synthetic Reviewed Source', source_path: 'synthetic.cbl',
        source_repository: 'synthetic/cbls', declared_issue_count: 2,
        content_hash: 'synthetic-hash', revision_sha: 'synthetic-revision',
      }]))
    }
    if (path === '/api/v1/issue-identity/cbl/9001/adoption-preview') {
      const entries = [
        {
          cbl_position: 0, cbl_entry_id: 1, series_name: 'Synthetic Series',
          issue_number: '105', series_group_id: 'synthetic-group', adoption_class: 'existing',
          adoption_decision: 'included_existing', adopted: true,
          resolved_issue_id: OVERALL_ISSUE, resolution_status: 'resolved_exact',
        },
        {
          cbl_position: 1, cbl_entry_id: 2, series_name: 'Synthetic Series',
          issue_number: '109', series_group_id: 'synthetic-group', adoption_class: 'existing',
          adoption_decision: 'included_existing', adopted: true,
          resolved_issue_id: ARC_LOCAL_ISSUE, resolution_status: 'resolved_exact',
        },
      ]
      return route.fulfill(json({
        source: {
          source_list_id: 9001, source_repository: 'synthetic/cbls',
          source_path: 'synthetic.cbl', content_hash: 'synthetic-hash', revision_sha: 'synthetic-revision',
        },
        total_positions: entries.length,
        entries,
        summary: {
          reused_existing_count: 2, missing_would_create_count: 0, excluded_count: 0,
          unresolved_count: 0, awaiting_opt_in_count: 0, final_adopted_count: 2,
          final_adopted_order: [0, 1], reused_existing_positions: [0, 1],
          missing_would_create_positions: [], excluded_positions: [], unresolved_positions: [],
          awaiting_opt_in_positions: [],
        },
      }))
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
      // SAFETY: this fixture handles only the alias editor's issue PATCH, whose JSON body may carry issue_number_alias.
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
      // History needs one owner-scoped action to mount its reviewable bulk-read
      // section; the undo itself is still backed by the synthetic operation below.
      return route.fulfill(json({
        items: [{
          event_id: 7701,
          type: 'issue_read',
          timestamp: '2026-11-29T00:00:00Z',
          issue_id: ARC_LOCAL_ISSUE,
          thread_id: THREAD_ID,
          thread_title: 'Synthetic Series',
          issue_number: '1',
        }],
        next_page_token: null,
      }))
    }
    if (path.startsWith('/api/v2/readingSessions')) {
      return route.fulfill(json({ sessions: [], next_page_token: null }))
    }
    if (path === '/api/v2/issue-read-operations/77' && method === 'GET') {
      return route.fulfill(json({
        id: 77, operation_type: 'bulk_mark_read', created_at: '2026-11-29T00:00:00Z',
        undone_at: null,
        items: [{ issue_id: ARC_LOCAL_ISSUE, thread_id: THREAD_ID, issue_number: '1', previous_status: 'unread' }],
      }))
    }
    if (path === '/api/v2/issue-read-operations/77/undo' && method === 'POST') {
      return route.fulfill(json({ skipped_issue_ids: [] }))
    }
    if (path.startsWith('/api/v2/roll/')) {
      if (path.endsWith('/bootstrap')) {
        return route.fulfill(json({
          session_id: 9001,
          user_id: 9001,
          pending_thread_id: null,
          last_rolled_result: null,
          session_mode: {
            active_bandwidth: 'balanced', predicted_bandwidth: 'balanced',
            bandwidth_confidence: null, bandwidth_source: 'manual', bandwidth_version: null,
            active_intent: 'random', predicted_intent: 'random', intent_confidence: null,
            intent_source: 'manual', intent_version: null, session_mode_correction_guidance: null,
          },
          active_thread: null,
          roll_recovery: null,
          bandwidth: {
            predicted_bandwidth: 'balanced', active_bandwidth: 'balanced',
            confidence: null, source: 'manual', mode_version: null,
          },
          rollable: [{
            thread: { id: THREAD_ID, title: 'Synthetic Series', format: 'Comics', tags: [] },
            issue: { id: ARC_LOCAL_ISSUE, number: '1', cover_url: null },
            identity: {
              source: 'unavailable', canonical_series_id: null,
              state: 'unresolved', series_mapping_state: 'unresolved',
            },
            reader: {
              latest_rating: null, average_rating: null, rating_count: null,
              read_count: 0, issue_count: 2, progress_scope: 'thread',
            },
            routes: [],
            overflow_routes_count: 0,
          }],
          pool_reason: 'ready',
          last_read: null,
          snoozed_threads: [],
          snoozed_count: 0,
          snoozed_thread_ids: [],
          timezone: null,
        }))
      }
      if (path.endsWith('/eligible-issue-ids')) {
        return route.fulfill(json({ die: 4, issue_ids: [ARC_LOCAL_ISSUE], thread_ids: [THREAD_ID] }))
      }
      if (path.endsWith('/die-state')) {
        return route.fulfill(json({ die: 4, ladder: [4, 6, 8, 10, 12, 20], default_die: 4, last_roll: null }))
      }
      return route.fulfill(json({ die: 4, ok: true }))
    }
    if (path === '/api/v2/reading-lists/issue-candidates') {
      return route.fulfill(json([]))
    }
    if (path === '/api/v2/seriesMappings:preview') {
      // SAFETY: this fixture handles only the sibling preview requested after
      // the confirm step; it reads the origin issue id and returns synthetic rows.
      const originId = (route.request().postDataJSON() as { origin_issue_id?: number }).origin_issue_id ?? ARC_LOCAL_ISSUE
      state.previewOriginId = originId
      return route.fulfill(json({
        counts: {
          already_confirmed: 0, excluded_special: 0, needs_review_ambiguous: 0,
          needs_review_conflict: 0, safe_exact_match: 1, unresolved: 0,
        },
        issued_at: 1795900000,
        preview_token: 'synthetic-preview-token',
        rows: [{
          row_id: `issue:${OVERALL_ISSUE}`,
          issue_id: OVERALL_ISSUE,
          issue_number: '105',
          title: 'Synthetic Overall 105',
          classification: 'safe_exact_match',
          thread_id: THREAD_ID,
          thread_title: 'Synthetic Series',
          current_mapping_status: 'unmapped',
          proposed_mapping: true,
          default_selected: true,
          metadata_refresh_required: false,
          reason: null,
        }],
        scope: {
          status: 'available',
          scope_key: 'synthetic-scope',
          origin_issue_id: originId,
          series_label: 'Synthetic Series',
          basis: 'confirmed_origin',
        },
      }))
    }
    if (path === '/api/v2/series-mapping-commits' && method === 'POST') {
      // SAFETY: the fixture owns the approval flow and reads only the approved ids.
      const body = route.request().postDataJSON() as {
        approved_row_ids?: string[]
        preview_token?: string
      }
      state.siblingCommit = { rows: body.approved_row_ids ?? [], token: body.preview_token ?? null }
      return route.fulfill(json({
        idempotency_key: 'synthetic-sibling-idempotency-key',
        confirmed_issue_ids: [OVERALL_ISSUE],
        already_confirmed_issue_ids: [],
        needs_review_issue_ids: [],
        hydration_queued_issue_ids: [],
        series_mapping: {
          provider: 'comicvine', external_id: '99001',
          status: 'confirmed', evidence_source: 'user_series_confirmation',
        },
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

  // Confirming one exact volume licenses a read-only sibling preview. The
  // sibling is an explicitly approved existing control, never a silent mapping.
  await expect.poll(() => state.previewOriginId).toBe(ARC_LOCAL_ISSUE)
  const siblingOffer = page.getByTestId('sibling-mapping-offer')
  await expect(siblingOffer).toBeVisible()
  await expect(siblingOffer.getByTestId('sibling-mapping-row')).toHaveCount(1)
  await expect(siblingOffer.getByTestId('sibling-mapping-row')).toHaveAttribute('data-classification', 'safe_exact_match')
  await siblingOffer.getByTestId('sibling-mapping-approve').click()
  await expect.poll(() => state.siblingCommit).toEqual({
    rows: [`issue:${OVERALL_ISSUE}`],
    token: 'synthetic-preview-token',
  })
  await expect(siblingOffer).toContainText('1 sibling issue')
  await siblingOffer.getByTestId('sibling-mapping-dismiss').click()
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

  // The accidental bulk completion is reachable from the originating surface:
  // the deep link lands on History with the owner's undo receipt still present,
  // and History is where the reader actually reopens it through the existing control.
  await page.goto(`/reading-lists/${LIST_ID}?view=reader`)
  await page.getByTestId('reading-list-first-actionable').getByTestId('recovery-undo-bulk-action').click()
  await expect(page).toHaveURL(/\/history$/)
  const bulkReads = page.getByTestId('bulk-read-operations')
  await expect(bulkReads).toBeVisible()
  await expect(bulkReads).toContainText('Operation #77')
  await bulkReads.getByRole('button', { name: 'Undo', exact: true }).click()
  await expect.poll(() =>
    state.writes.includes('POST /api/v2/issue-read-operations/77/undo'),
  ).toBe(true)
  await expect(page.getByRole('status').filter({ hasText: 'Bulk read undone.' })).toBeVisible()
  expect(await page.evaluate(() =>
    Object.keys(window.localStorage).some((key) => key.startsWith('issueReadOperation:')),
  )).toBe(false)

  // Returning to Roll keeps the scoped eligible face from the same fixtures.
  await page.goto('/roll', { waitUntil: 'domcontentloaded' })
  await expect(page.getByRole('button', { name: /Die face 1: Synthetic Series, issue 1/ })).toBeVisible()
})

test('synthetic cycle is caught before commit and authored order changes only by reviewed choice', async ({ page }) => {
  const state = initialState()
  await installSyntheticApi(page, state)
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto(`/reading-lists/${LIST_ID}`, { waitUntil: 'domcontentloaded' })

  const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
  await expect(builder).toBeVisible()
  await builder.getByLabel('Name', { exact: true }).fill('Synthetic List Reviewed')
  state.cycleErrorArmed = true
  await builder.getByRole('button', { name: 'Save custom CBL' }).click()

  const cycleAlert = page.getByRole('alert').filter({ hasText: 'would create a reading cycle' })
  await expect(cycleAlert).toContainText('Synthetic Series #2 → Synthetic Series #1')
  expect(state.cycleRejected).toBe(true)
  expect(state.reviewCommitted).toBe(false)

  // A reviewed replacement is the only path that changes the authored sequence.
  state.cycleErrorArmed = false
  await page.goto(`/reading-lists/${LIST_ID}`, { waitUntil: 'domcontentloaded' })
  await builder.getByRole('button', { name: 'Replace using CBL' }).click()
  await page.getByLabel('Search global CBL sources').fill('Synthetic Reviewed')
  await page.getByRole('button', { name: 'Find CBLs' }).click()
  await page.getByRole('button', { name: /Synthetic Reviewed Source/ }).click()
  const review = page.getByTestId('cbl-replace-review')
  await expect(review).toBeVisible()
  await expect(review.getByTestId(`after-${OVERALL_ISSUE}`)).toBeVisible()
  await expect(review.getByTestId(`after-${ARC_LOCAL_ISSUE}`)).toBeVisible()
  await review.getByTestId('confirm-replace').click()
  await expect.poll(() => state.reviewCommitted).toBe(true)
  expect(state.reviewPayload).toMatchObject({ issue_ids: [OVERALL_ISSUE, ARC_LOCAL_ISSUE] })

  // The reader still explains the authored order and never silently reorders it.
  await page.goto(`/reading-lists/${LIST_ID}?view=reader`)
  const conflict = page.getByTestId('authored-order-conflict')
  await expect(conflict.getByTestId('authored-order-conflict-message')).toContainText(
    'This list places #109 before #105.',
  )
  const rows = page.getByTestId('reading-list-reader-entry')
  await expect(rows.nth(0)).toContainText('#1')
  await expect(rows.nth(0)).toContainText('Provider #109')
  await expect(rows.nth(1)).toContainText('#2')
  await expect(rows.nth(1)).toContainText('(105)')
  await conflict.getByTestId('recovery-review-reading-order').focus()
  await page.keyboard.press('Enter')
  await expect(page).toHaveURL(new RegExp(`/reading-lists/${LIST_ID}$`))
})
