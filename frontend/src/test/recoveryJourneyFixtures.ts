/**
 * Shared synthetic fixtures for the issue #4657 recovery journeys (#6160).
 *
 * Every payload produced here is synthetic: no real title, issue id or account
 * identifier exists anywhere in this module. The installers bind one bounded
 * route per endpoint so the journeys drive the real router, the real navigation
 * and the real recovery surfaces against deterministic data instead of owner
 * history. State is a plain mutable object so a journey can flip the same
 * fixture (blocked row -> available row, cycle -> repaired graph) exactly when
 * its recovery action commits, and assert the surfaces agree afterwards.
 */
import { expect, type Page } from '@playwright/test'
import type { ReadingListReader } from '../services/api-custom-cbl'

export const SYNTHETIC_SERIES = 'Synthetic Series'
export const SYNTHETIC_SIBLING = 'Synthetic Companion'
export const SYNTHETIC_LIST_NAME = 'Synthetic Recovery List'

/** One eligible Roll face the pool can map to a die result. */
export interface RollFace {
  threadId: number
  threadTitle: string
  issueId: number
  issueNumber: string
}

/** One synthetic issue-card projection served by the batched cards read. */
export interface RecoveryIssueCard {
  issue_id: number
  thread_id: number
  thread_title: string
  issue_number: string
  status: 'read' | 'unread'
  rating: number | null
  mapping_state: string
  has_confirmed_identity: boolean
  issue_number_alias: string | null
  provider_issue_number: string | null
  comicvine_issue_id: number | null
  cover_image_url: string | null
}

/** One issue a recovery boundary waits on, with its reading-list context. */
export interface RecoveryBoundaryIssue {
  issue_id: number
  issue_number: string
  label: string
  reading_lists: Array<{ list_id: number; mode: string; name: string }>
  thread_id: number
  thread_title: string
  volume_label: string | null
}

/** The recovery editor slot a boundary offers; synthetic fixtures stay null. */
export interface RecoveryBoundaryEditor {
  issue_id: number
  issue_number: string
}

/** The next actionable target inside a recovery boundary. */
export interface RecoveryBoundaryNext {
  issue: RecoveryBoundaryIssue
  editor: RecoveryBoundaryEditor | null
}

/** Blocker kinds a recovery boundary can carry. */
export interface RecoveryBoundaryBlocker {
  kind: string
  origin: string
  reason: string
  waiting_on: RecoveryBoundaryIssue[]
  editor: RecoveryBoundaryEditor | null
}

/** A blocked or available recovery boundary for one thread. */
export interface RecoveryBoundary {
  thread_id: number
  state: 'blocked' | 'available'
  summary: string
  next: RecoveryBoundaryNext | null
  blockers: RecoveryBoundaryBlocker[]
}

/** One synthetic issue-card projection built from a safe input. */
export function syntheticIssueCard(input: {
  issueId: number
  threadId: number
  threadTitle?: string
  issueNumber: string
  status?: 'read' | 'unread'
  mappingState?: string
  hasConfirmedIdentity?: boolean
  issueNumberAlias?: string | null
  providerIssueNumber?: string | null
}): RecoveryIssueCard {
  return {
    issue_id: input.issueId,
    thread_id: input.threadId,
    thread_title: input.threadTitle ?? SYNTHETIC_SERIES,
    issue_number: input.issueNumber,
    status: input.status ?? 'unread',
    rating: null,
    mapping_state: input.mappingState ?? 'unmapped',
    has_confirmed_identity: input.hasConfirmedIdentity ?? false,
    issue_number_alias: input.issueNumberAlias ?? null,
    provider_issue_number: input.providerIssueNumber ?? null,
    comicvine_issue_id: null,
    cover_image_url: null,
  }
}

/** One blocked canonical boundary naming the issue a recovery link targets. */
export function blockedRecoveryBoundary(input: {
  threadId: number
  issueId: number
  issueNumber: string
  seriesTitle?: string
  reason: string
  summary?: string
  listId?: number | null
}): RecoveryBoundary {
  const seriesTitle = input.seriesTitle ?? SYNTHETIC_SERIES
  const issue: RecoveryBoundaryIssue = {
    issue_id: input.issueId,
    issue_number: input.issueNumber,
    label: `${seriesTitle} #${input.issueNumber}`,
    reading_lists: input.listId
      ? [{ list_id: input.listId, mode: 'strict', name: SYNTHETIC_LIST_NAME }]
      : [],
    thread_id: input.threadId,
    thread_title: seriesTitle,
    volume_label: null,
  }
  return {
    thread_id: input.threadId,
    state: 'blocked',
    summary: input.summary ?? `Waiting on ${seriesTitle} #${input.issueNumber}`,
    next: { issue, editor: null },
    blockers: [
      {
        kind: 'identity',
        origin: 'reading_list',
        reason: input.reason,
        waiting_on: [issue],
        editor: null,
      },
    ],
  }
}

/** The available projection a row returns to once its recovery action commits. */
export function availableBoundary(threadId: number): RecoveryBoundary {
  return {
    thread_id: threadId,
    state: 'available',
    summary: 'Available now',
    next: null,
    blockers: [],
  }
}

/** One ordering edge participating in a stored reading-order cycle. */
export interface RecoveryGraphCycleEdge {
  kind: string
  origin: string
  list_id: number | null
  list_name: string
  prerequisite_id: number | null
  source: RecoveryGraphCycleEndpoint
  target: RecoveryGraphCycleEndpoint
}

/** One endpoint (issue) of a stored ordering edge. */
export interface RecoveryGraphCycleEndpoint {
  issue_id: number
  issue_number: string
  series_title: string
  thread_id: number
}

/** One stored ordering cycle reported by the reading graph. */
export interface RecoveryGraphCycle {
  message: string
  edges: RecoveryGraphCycleEdge[]
}

/** One stored ordering rule a repair can remove. */
export interface RecoveryGraphRepair {
  action: string
  label: string
  detail: string
  list_id: number
  issue_id: number | null
  prerequisite_id: number | null
}

/** One list or thread a stored ordering repair affects. */
export interface RecoveryGraphAffected {
  list_id?: number | null
  thread_id?: number | null
}

/** Reading-graph status response for one recovery journey. */
export interface RecoveryGraph {
  status: string
  cycles: RecoveryGraphCycle[]
  cyclic_issue_ids: number[]
  repairs: RecoveryGraphRepair[]
  affected_lists: RecoveryGraphAffected[]
  affected_threads: RecoveryGraphAffected[]
  unresolved_reference_count: number
}

/** The healthy graph a committed repair settles into. */
export function repairedGraph(): RecoveryGraph {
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

/** ComicVine volume offered by the synthetic series search stub. */
export interface RecoveryComicvineVolume {
  comicvine_volume_id: number
  name: string
  publisher: string
  start_year: number
  issue_count: number
  site_detail_url: string | null
  image: string | null
}

/** One ComicVine issue candidate offered for the selected volume. */
export interface RecoveryComicvineIssue {
  comicvine_issue_id: number
  issue_number: string
  name: string
  cover_date: string | null
  store_date: string | null
  image_url: string | null
  site_detail_url: string | null
}

/** Series-mapping preview row classification and reviewed-commit stance. */
export interface RecoveryMappingPreviewRow {
  row_id: string
  issue_id: number
  issue_number: string
  title: string
  classification: string
  thread_id: number
  thread_title: string
  current_mapping_status: string
  proposed_mapping: boolean
  default_selected: boolean
  metadata_refresh_required: boolean
  reason: string | null
}

/** Series-mapping preview response for the Queue Map series dialog. */
export interface RecoveryMappingPreview {
  preview_token: string | null
  scope: {
    status: string
    scope_key: string
    origin_issue_id: number
    series_label: string
    basis: string | null
  }
  provider_series: {
    id: string
    name: string
    publisher: string
    start_year: number
    count_of_issues: number
    site_detail_url: string | null
    image: string | null
  }
  counts: {
    already_confirmed: number
    safe_exact_match: number
    needs_review_ambiguous: number
    needs_review_conflict: number
    unresolved: number
    excluded_special: number
  }
  rows: RecoveryMappingPreviewRow[]
  issued_at: number
  expires_at: number | null
}

/** One reviewed recovery decision a resolution apply may consume. */
export interface RecoveryJourneyDecision {
  kind: string
  description: string
  safe: boolean
  requires_decision: boolean
  decision_key: string | null
}

/** Reviewed recovery decisions keyed by decision key. */
export interface RecoveryJourneyDecisions {
  readonly [decisionKey: string]: RecoveryJourneyDecision
}

/** Synthetic recovery request body parsed at the route boundary. */
export interface RecoveryJourneyRequestBody {
  readonly confirm?: boolean
  readonly approved_row_ids?: readonly string[]
  readonly decisions?: RecoveryJourneyDecisions
  readonly issue_ids?: readonly number[]
  readonly thread_ids?: readonly number[]
}

/** One read-history fact inside a duplicate group. */
export interface RecoveryDuplicateEvidence {
  issue_id: number
  thread_id: number
  thread_title: string
  issue_number: string
  status: string
  read_at: string | null
  created_at: string
  merged_into_issue_id: number | null
  comicvine_issue_id: string | null
  comicvine_volume_id: number
  comicvine_issue_number: string
  comicvine_story_number: string | null
  rating_events: unknown[]
  read_events: unknown[]
  list_memberships: unknown[]
  is_synthetic_placeholder_read: boolean
}

/** One reviewed duplicate-resolution decision an apply may consume. */
export interface RecoveryDuplicateAction {
  kind: string
  description: string
  safe: boolean
  requires_decision: boolean
  decision_key: string | null
}

/** One detected duplicate-group outcome and its reviewed-choice affordances. */
export interface RecoveryDuplicateGroup {
  group_key: string
  confidence: string
  reason: string
  evidence: RecoveryDuplicateEvidence[]
  suggested_canonical_issue_id: number
  suggested_duplicate_issue_ids: number[]
}

/** Duplicate reconciliation preview response for one flagged group. */
export interface RecoveryDuplicatePreview {
  canonical_issue_id: number
  duplicate_issue_ids: number[]
  canonical: RecoveryDuplicateEvidence
  duplicates: RecoveryDuplicateEvidence[]
  actions: RecoveryDuplicateAction[]
  warnings: string[]
  can_apply: boolean
  preview_token: string
}

/** One persisted bulk read operation discoverable from History. */
export interface RecoveryBulkOperation {
  threadId: number
  operation: RecoveryBulkOperationRecord
}

export interface RecoveryBulkOperationRecord {
  id: number
  undone_at: string | null
}

/** Series-mapping commit outcome for one reviewed preview. */
export interface RecoverySeriesMappingCommitResponse {
  idempotency_key: string
  confirmed_issue_ids: number[]
  already_confirmed_issue_ids: number[]
  needs_review_issue_ids: number[]
  hydration_queued_issue_ids: number[]
  series_mapping: {
    provider: string
    external_id: string
    status: string
    evidence_source: string
  }
}

/** Shared mutable fixture state for one recovery journey. */
export interface RecoveryJourneyState {
  /** Canonical boundary projections keyed by thread id. */
  boundaries: Record<number, RecoveryBoundary>
  /** Issue-card projections keyed by issue id. */
  cards: Record<number, RecoveryIssueCard>
  /** Reading-graph status response. */
  graph: RecoveryGraph
  /** ComicVine volume offered by the search stub. */
  comicvineVolume: RecoveryComicvineVolume | null
  /** ComicVine issue candidates offered for the selected volume. */
  comicvineIssues: RecoveryComicvineIssue[]
  /** Series-mapping preview response for the Queue Map series dialog. */
  mappingPreview: RecoveryMappingPreview | null
  /** Detected duplicate groups. */
  duplicateGroups: RecoveryDuplicateGroup[]
  /** Duplicate reconciliation preview response. */
  duplicatePreview: RecoveryDuplicatePreview | null
  /** Persisted bulk read operations discoverable from History. */
  bulkOperations: Array<{ threadId: number; operation: RecoveryBulkOperationRecord }>
  /** Identity confirmations performed by the journey so far. */
  identityConfirmations: number
  /** Series mapping commits performed by the journey so far. */
  seriesMappingCommits: Array<{ approvedRowIds: string[] }>
  /** Duplicate reconciliation applies performed by the journey so far. */
  duplicateApplies: number
  /** Duplicate reconciliation undos performed by the journey so far. */
  duplicateUndos: number
  /** Reading-graph repair previews performed by the journey so far. */
  repairPreviews: number
  /** Reading-graph repair applies performed by the journey so far. */
  repairApplies: number
  /** Bulk read undos performed by the journey so far. */
  bulkUndos: number
}

export function createRecoveryJourneyState(): RecoveryJourneyState {
  return {
    boundaries: {},
    cards: {},
    graph: {
      status: 'ok',
      cycles: [],
      cyclic_issue_ids: [],
      repairs: [],
      affected_lists: [],
      affected_threads: [],
      unresolved_reference_count: 0,
    },
    comicvineVolume: null,
    comicvineIssues: [],
    mappingPreview: null,
    duplicateGroups: [],
    duplicatePreview: null,
    bulkOperations: [],
    identityConfirmations: 0,
    seriesMappingCommits: [],
    duplicateApplies: 0,
    duplicateUndos: 0,
    repairPreviews: 0,
    repairApplies: 0,
    bulkUndos: 0,
  }
}

/** A safe recovery request body carries only integer ids to be filtered downstream. */
export function requestedIds(body: RecoveryJourneyRequestBody): number[] {
  return (body.issue_ids ?? []).filter((id) => Number.isInteger(id))
}

/** A safe recovery request body carries only integer thread ids to be filtered downstream. */
export function requestedThreadIds(body: RecoveryJourneyRequestBody): number[] {
  return (body.thread_ids ?? []).filter((id) => Number.isInteger(id))
}

/** Open the real Roll page and prove the expected face is in the live pool. */
export async function assertRollOffersFace(page: Page, seriesTitle: string): Promise<void> {
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  await expect(page.getByTestId('roll-stage')).toBeVisible()
  await page.getByTestId('roll-candidates-trigger').click()
  const dialog = page.getByTestId('roll-candidates-dialog')
  const escaped = seriesTitle.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
  await expect(dialog.getByRole('button', { name: new RegExp(`^Die face \\d+: ${escaped}(,|:|$)`) })).toHaveCount(1)
  await page.keyboard.press('Escape')
}

/** Open the real Roll page and prove a series is no longer eligible. */
export async function assertRollOmitsFace(page: Page, seriesTitle: string): Promise<void> {
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  await expect(page.getByTestId('roll-stage')).toBeVisible()
  await page.getByTestId('roll-candidates-trigger').click()
  const dialog = page.getByTestId('roll-candidates-dialog')
  const escaped = seriesTitle.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
  await expect(dialog.getByRole('button', { name: new RegExp(`^Die face \\d+: ${escaped}(,|:|$)`) })).toHaveCount(0)
  await page.keyboard.press('Escape')
}

/** A recovery link answers to the keyboard alone and lands on its deep link. */
export async function activateRecoveryLinkByKeyboard(page: Page, testId: string, expectedUrl: RegExp): Promise<void> {
  const link = page.getByTestId(testId)
  await expect(link).toBeVisible()
  await link.focus()
  expect(await page.evaluate(() => document.activeElement?.getAttribute('data-testid'))).toBe(testId)
  await page.keyboard.press('Enter')
  await expect(page).toHaveURL(expectedUrl)
}

/** Reading-list reader payload whose authored order disagrees with numbering. */
export function syntheticReadingListReader(listId: number, name: string): ReadingListReader {
  return {
    list_id: listId,
    name,
    mode: 'strict',
    entries: [
      {
        id: 1,
        position: 1,
        issue_id: 9001,
        thread_id: 4101,
        series_name: SYNTHETIC_SERIES,
        issue_number: '109',
        status: 'unread',
        gate: 'none',
        skipped: false,
        is_checkpoint: false,
        availability: 'blocked',
        checkpoint_target_issue_ids: [],
        explanation: {
          is_blocked: true,
          blocking_reasons: ['Strict order in Synthetic Recovery List: waiting on Synthetic Series #105'],
          blocking_dependencies: [
            {
              issue_id: 9003,
              thread_id: 4102,
              thread_title: 'Synthetic Prerequisite',
              issue_number: '105',
              label: 'Reader prerequisite: waiting on Synthetic Prerequisite #105',
              list_id: null,
            },
          ],
        },
      },
      {
        id: 2,
        position: 2,
        issue_id: 9002,
        thread_id: 4101,
        series_name: SYNTHETIC_SERIES,
        issue_number: '105',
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
