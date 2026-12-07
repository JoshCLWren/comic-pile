/**
 * Shared synthetic fixtures for the issue #4657 recovery journey (child #6160).
 *
 * Every title, issue number and id here is synthetic. The module only supplies
 * deterministic API payloads for the recovery surfaces plus small helpers that
 * return to the originating surface, assert the authored order is unchanged and
 * check Roll eligibility. Auth and navigation stay real through the shared
 * `./fixtures` page fixtures, so this module never fakes a session.
 */
import {
  expect,
  type Locator,
  type Page,
  type Route,
} from '@playwright/test'
import {
  authHeaders,
  dismissRollNudgeIfPresent,
  rollPoolThreadByTitle,
  waitForRollPageReady,
} from './helpers'
import { openRollCandidates } from './rollCandidates'
import type { ReadingListReader, CustomCBL } from '../services/api-custom-cbl'
import type { IssueCard } from '../services/issueCardsApi'
import type { ReadingGraphResponse } from '../services/api-reading-graph'
import type { IssueIdentityResponse } from '../services/api-comicvine'
import type {
  DuplicateDetectionResponse,
  DuplicateIssueEvidence,
  ReconcilePreviewResponse,
} from '../types'
import type { IssueReadOperationResponse } from '../services/api-issues'

export const RECOVERY_SERIES = 'Synthetic Recovery'
export const RECOVERY_LIST_NAME = 'Synthetic Recovery List'

/**
 * One synthetic Reading List reader whose two authored entries belong to the
 * same real series. Provider numbering defaults to a deliberate conflict
 * (`#109` before `#105`) so the authored-order explanation is exercised.
 */
export interface RecoveryReaderFixture {
  listId: number
  threadId: number
  /** Exact owned issue ids placed first and second in the authored order. */
  issueIds: readonly [number, number]
  /** Reader-named blocker reasons attached to the first entry only. */
  reasons: readonly string[]
  alias?: string | null
  mappingState?: 'unmapped' | 'confirmed'
  /** Confirmed provider numbering for the two authored entries. */
  providerNumbers?: readonly [string | null, string | null]
  /** Canonical `/reading-graph` projection; defaults to a healthy graph. */
  graph?: ReadingGraphResponse
}

const AUTHORED = ['1', '2'] as const
const PROVIDER = ['109', '105'] as const

/** Canonical healthy graph so the recovery card stays hidden. */
export function healthyGraph(): ReadingGraphResponse {
  return {
    status: 'ok',
    cycles: [],
    cyclic_issue_ids: [],
    repairs: [],
    affected_lists: [],
    affected_threads: [],
    unresolved_reference_count: 0,
  }
}

/** Canonical persisted cycle with one server-offered repair. */
export function cycleGraph(
  issueIds: readonly [number, number],
  threadId: number,
): ReadingGraphResponse {
  return {
    status: 'cycle',
    cycles: [
      {
        message: 'Synthetic ordering cycle',
        edges: [
          {
            source: {
              issue_id: issueIds[0],
              issue_number: AUTHORED[0],
              thread_id: threadId,
              series_title: RECOVERY_SERIES,
            },
            target: {
              issue_id: issueIds[1],
              issue_number: AUTHORED[1],
              thread_id: threadId,
              series_title: RECOVERY_SERIES,
            },
            origin: `list ${RECOVERY_LIST_NAME}`,
            kind: 'strict_order',
            list_id: 1,
            list_name: RECOVERY_LIST_NAME,
            prerequisite_id: null,
          },
        ],
      },
    ],
    cyclic_issue_ids: [issueIds[0], issueIds[1]],
    affected_lists: [{ list_id: 1, name: RECOVERY_LIST_NAME, mode: 'strict' }],
    affected_threads: [{ thread_id: threadId, title: RECOVERY_SERIES }],
    repairs: [
      {
        action: 'delete_list',
        label: 'Remove synthetic ordering rule',
        detail: 'Removes the synthetic ordering rule. Reading history is preserved.',
        list_id: 1,
        issue_id: null,
        prerequisite_id: null,
      },
    ],
    unresolved_reference_count: 0,
  }
}

/** Canonical Reading List reader projection for the synthetic list. */
export function syntheticRecoveryReader(fx: RecoveryReaderFixture): ReadingListReader {
  return {
    list_id: fx.listId,
    name: RECOVERY_LIST_NAME,
    mode: 'strict',
    entries: [0, 1].map((index) => ({
      id: index + 1,
      position: index + 1,
      issue_id: fx.issueIds[index],
      thread_id: fx.threadId,
      series_name: RECOVERY_SERIES,
      issue_number: AUTHORED[index],
      status: 'unread',
      gate: 'none',
      skipped: false,
      is_checkpoint: false,
      availability: 'blocked',
      checkpoint_target_issue_ids: [],
      explanation: {
        is_blocked: true,
        blocking_reasons: index === 0 ? [...fx.reasons] : [],
        blocking_dependencies: [],
      },
    })),
  }
}

/** Batched issue card projection for one requested owned issue id. */
export function syntheticRecoveryCard(
  fx: RecoveryReaderFixture,
  issueId: number,
): IssueCard {
  const index = fx.issueIds.indexOf(issueId)
  const provider = index === 0 || index === 1
    ? (fx.providerNumbers ?? PROVIDER)[index]
    : null
  const confirmed = fx.mappingState === 'confirmed'
  return {
    issue_id: issueId,
    thread_id: fx.threadId,
    thread_title: RECOVERY_SERIES,
    issue_number: index === 0 || index === 1 ? AUTHORED[index] : AUTHORED[0],
    issue_number_alias: index === 0 ? (fx.alias ?? null) : null,
    provider_issue_number: provider ?? null,
    mapping_state: confirmed ? 'confirmed' : 'unmapped',
    has_confirmed_identity: confirmed,
    comicvine_issue_id: confirmed ? '880109' : null,
    cover_image_url: null,
    status: 'unread',
    rating: null,
  }
}

/** Committed Reading List envelope returned after a reviewed correction. */
export function syntheticRecoveryList(fx: RecoveryReaderFixture): CustomCBL {
  return {
    id: fx.listId,
    user_id: 1,
    name: RECOVERY_LIST_NAME,
    description: null,
    mode: 'strict',
    issue_count: 2,
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-02T00:00:00Z',
    entries: [1, 0].map((index, position) => ({
      id: position + 1,
      position: position + 1,
      issue_id: fx.issueIds[index],
      thread_id: fx.threadId,
      series_name: RECOVERY_SERIES,
      issue_number: AUTHORED[index],
      status: 'unread',
      gate: 'none',
      skipped: false,
      is_checkpoint: false,
    })),
    warnings: [],
  }
}

/** Confirmed owned identity after an exact ComicVine match. */
export function confirmedIdentity(issueId: number, threadId: number): IssueIdentityResponse {
  return {
    issue_id: issueId,
    thread_id: threadId,
    thread_title: RECOVERY_SERIES,
    has_confirmed_identity: true,
    has_unresolved: false,
    comicvine_issue_id: '880109',
    candidate_mappings: [],
    confirmed_mappings: [
      {
        external_identity_id: 880109,
        provider: 'comicvine',
        comicvine_id: '880109',
        status: 'confirmed',
        confidence: 1,
      },
    ],
  }
}

/** Unmapped owned identity before the reader confirms an exact match. */
export function unconfirmedIdentity(issueId: number, threadId: number): IssueIdentityResponse {
  return {
    issue_id: issueId,
    thread_id: threadId,
    thread_title: RECOVERY_SERIES,
    has_confirmed_identity: false,
    has_unresolved: false,
    comicvine_issue_id: null,
    candidate_mappings: [],
    confirmed_mappings: [],
  }
}

function duplicateEvidence(issueId: number, issueNumber: string): DuplicateIssueEvidence {
  return {
    issue_id: issueId,
    thread_id: 1,
    thread_title: RECOVERY_SERIES,
    issue_number: issueNumber,
    status: 'read',
    read_at: '2026-01-02T00:00:00Z',
    created_at: '2026-01-01T00:00:00Z',
    merged_into_issue_id: null,
    comicvine_issue_id: null,
    comicvine_volume_id: null,
    rating_events: [],
    read_events: [],
    list_memberships: [],
    is_synthetic_placeholder_read: false,
  }
}

/** Duplicate detection group for one canonical/duplicate pair. */
export function duplicateDetect(canonicalId: number, duplicateId: number): DuplicateDetectionResponse {
  return {
    groups: [
      {
        group_key: 'synthetic-duplicate-group',
        confidence: 'high',
        reason: 'Synthetic duplicate advisory',
        evidence: [duplicateEvidence(canonicalId, '1'), duplicateEvidence(duplicateId, '2')],
        suggested_canonical_issue_id: canonicalId,
        suggested_duplicate_issue_ids: [duplicateId],
      },
    ],
  }
}

/** Duplicate reconciliation preview the reader must approve. */
export function duplicatePreview(canonicalId: number, duplicateId: number): ReconcilePreviewResponse {
  return {
    canonical_issue_id: canonicalId,
    duplicate_issue_ids: [duplicateId],
    canonical: duplicateEvidence(canonicalId, '1'),
    duplicates: [duplicateEvidence(duplicateId, '2')],
    actions: [
      {
        kind: 'safe_link',
        description: 'Synthetic safe link',
        safe: true,
        requires_decision: false,
        decision_key: null,
      },
    ],
    warnings: [],
    can_apply: true,
    preview_token: 'synthetic-duplicate-token',
  }
}

/** Undoable bulk read operation hydrated from a persisted receipt. */
export function bulkReadOperation(
  operationId: number,
  issueId: number,
  threadId: number,
): IssueReadOperationResponse {
  return {
    id: operationId,
    operation_type: 'bulk_mark_read',
    created_at: '2026-12-01T00:00:00Z',
    undone_at: null,
    items: [
      {
        issue_id: issueId,
        thread_id: threadId,
        issue_number: AUTHORED[0],
        previous_status: 'unread',
      },
    ],
  }
}

/** Install the reader, cards, graph and tag projections for one synthetic list. */
export async function installRecoveryReaderRoutes(
  page: Page,
  fx: RecoveryReaderFixture,
): Promise<void> {
  await page.route(`**/api/v2/reading-lists/${fx.listId}/reader`, (route: Route) =>
    route.fulfill({ json: syntheticRecoveryReader(fx) }),
  )
  await page.route('**/api/v2/issues/cards', (route: Route) => {
    // SAFETY: the app posts { issue_ids } to this bounded batch endpoint; only that field is read.
    const ids = (route.request().postDataJSON() as { issue_ids?: number[] }).issue_ids ?? []
    return route.fulfill({
      json: { items: ids.map((issueId) => syntheticRecoveryCard(fx, issueId)) },
    })
  })
  await page.route('**/api/v2/reading-graph', (route: Route) =>
    route.fulfill({ json: fx.graph ?? healthyGraph() }),
  )
  await page.route('**/api/v2/tags/effective/threads/*/issues', (route: Route) =>
    route.fulfill({ json: { thread_id: fx.threadId, issues: [] } }),
  )
}

/** Open the synthetic reader and wait for the first actionable blocker. */
export async function openRecoveryReader(page: Page, fx: RecoveryReaderFixture): Promise<void> {
  await installRecoveryReaderRoutes(page, fx)
  await page.goto(`/reading-lists/${fx.listId}?view=reader`, { waitUntil: 'domcontentloaded' })
  await expect(page.getByTestId('reading-list-first-actionable')).toBeVisible()
}

/** Create a real owned Reading List so the synthetic reader has an owner. */
export async function createRecoveryList(
  page: Page,
  name: string,
  issueIds: readonly number[],
): Promise<number> {
  const headers = await authHeaders(page)
  const response = await page.request.post('/api/v2/reading-lists', {
    headers,
    data: {
      name,
      description: 'Synthetic #4657 journey fixture',
      mode: 'strict',
      issue_ids: [...issueIds],
      entry_intents: Object.fromEntries(
        issueIds.map((issueId) => [issueId, { gate: 'none', skipped: false }]),
      ),
      checkpoint_issue_ids: [],
    },
  })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the create endpoint returns the canonical Reading List envelope; only its id is read.
  return ((await response.json()) as { id: number }).id
}

/** Read the ordered owned issue ids of one real thread. */
export async function recoveryThreadIssueIds(page: Page, threadId: number): Promise<number[]> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/threads/${threadId}/issues`, { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the endpoint returns the canonical issue list envelope; only the ids are read.
  const data = (await response.json()) as { issues: Array<{ id: number }> }
  return data.issues.map((issue) => issue.id)
}

/** Build a synthetic reader around a real thread and open it. */
export async function openRecoveryReaderThen(
  page: Page,
  threadId: number,
  reasons: readonly string[],
  options: Partial<
    Pick<RecoveryReaderFixture, 'alias' | 'mappingState' | 'providerNumbers' | 'graph'>
  > = {},
): Promise<RecoveryReaderFixture> {
  const issueIds = await recoveryThreadIssueIds(page, threadId)
  expect(issueIds.length).toBeGreaterThanOrEqual(2)
  const listId = await createRecoveryList(page, RECOVERY_LIST_NAME, issueIds)
  const fx: RecoveryReaderFixture = {
    listId,
    threadId,
    issueIds: [issueIds[0], issueIds[1]],
    reasons,
    ...options,
  }
  await openRecoveryReader(page, fx)
  return fx
}

/** Return to the reader and assert the authored order never moved. */
export async function expectAuthoredOrderUnchanged(
  page: Page,
  fx: RecoveryReaderFixture,
): Promise<void> {
  await page.goto(`/reading-lists/${fx.listId}?view=reader`, { waitUntil: 'domcontentloaded' })
  const rows = page.getByTestId('reading-list-reader-entry')
  await expect(rows).toHaveCount(2)
  await expect(rows.nth(0)).toContainText(`${RECOVERY_SERIES} #${AUTHORED[0]}`)
  await expect(rows.nth(1)).toContainText(`${RECOVERY_SERIES} #${AUTHORED[1]}`)
}

/** The synthetic series is still offered by the real Roll pool. */
export async function expectRollEligible(page: Page, seriesTitle: string): Promise<void> {
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  await dismissRollNudgeIfPresent(page)
  await waitForRollPageReady(page)
  await openRollCandidates(page)
  await expect(rollPoolThreadByTitle(page, seriesTitle)).toBeVisible()
}

/** Assert one actionable control keeps the 44px mobile target minimum. */
export async function expectMinTouchTarget(locator: Locator, min = 44): Promise<void> {
  const box = await locator.boundingBox()
  expect(box, 'the actionable target must render').not.toBeNull()
  // SAFETY: the assertion above proves the rendered box exists.
  expect(box!.height).toBeGreaterThanOrEqual(min)
}
