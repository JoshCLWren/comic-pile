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
import type {
  RecoveryBoundary,
  RecoveryBoundaryBlocker,
  RecoveryBoundaryEditor,
  RecoveryBoundaryIssue,
  RecoveryBoundaryNext,
  RecoveryBulkOperation,
  RecoveryBulkOperationRecord,
  RecoveryComicvineIssue,
  RecoveryComicvineVolume,
  RecoveryDuplicateAction,
  RecoveryDuplicateEvidence,
  RecoveryDuplicateGroup,
  RecoveryDuplicatePreview,
  RecoveryGraph,
  RecoveryGraphAffected,
  RecoveryGraphCycle,
  RecoveryGraphCycleEdge,
  RecoveryGraphCycleEndpoint,
  RecoveryGraphRepair,
  RecoveryIssueCard,
  RecoveryJourneyDecision,
  RecoveryJourneyDecisions,
  RecoveryJourneyRequestBody,
  RecoveryMappingPreview,
  RecoveryMappingPreviewRow,
  RecoverySeriesMappingCommitResponse,
  RollFace,
} from './recoveryJourneyContracts'

export type {
  RecoveryBoundary,
  RecoveryBoundaryBlocker,
  RecoveryBoundaryEditor,
  RecoveryBoundaryIssue,
  RecoveryBoundaryNext,
  RecoveryBulkOperation,
  RecoveryBulkOperationRecord,
  RecoveryComicvineIssue,
  RecoveryComicvineVolume,
  RecoveryDuplicateAction,
  RecoveryDuplicateEvidence,
  RecoveryDuplicateGroup,
  RecoveryDuplicatePreview,
  RecoveryGraph,
  RecoveryGraphAffected,
  RecoveryGraphCycle,
  RecoveryGraphCycleEdge,
  RecoveryGraphCycleEndpoint,
  RecoveryGraphRepair,
  RecoveryIssueCard,
  RecoveryJourneyDecision,
  RecoveryJourneyDecisions,
  RecoveryJourneyRequestBody,
  RecoveryMappingPreview,
  RecoveryMappingPreviewRow,
  RecoverySeriesMappingCommitResponse,
  RollFace,
} from './recoveryJourneyContracts'

export const SYNTHETIC_SERIES = 'Synthetic Series'
export const SYNTHETIC_SIBLING = 'Synthetic Companion'
export const SYNTHETIC_LIST_NAME = 'Synthetic Recovery List'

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

/**
 * The available projection a row returns to once its recovery action commits.
 *
 * The optional next issue is what the Roll pool derives its eligible faces
 * from, so a journey's committed recovery — not an arbitrary list literal —
 * decides which comics Roll can offer.
 */
export function availableBoundary(
  threadId: number,
  next?: { issueId: number; issueNumber: string; seriesTitle?: string },
): RecoveryBoundary {
  const seriesTitle = next?.seriesTitle ?? SYNTHETIC_SERIES
  const issue: RecoveryBoundaryIssue | null = next
    ? {
        issue_id: next.issueId,
        issue_number: next.issueNumber,
        label: `${seriesTitle} #${next.issueNumber}`,
        reading_lists: [],
        thread_id: threadId,
        thread_title: seriesTitle,
        volume_label: null,
      }
    : null
  return {
    thread_id: threadId,
    state: 'available',
    summary: 'Available now',
    next: issue ? { issue, editor: null } : null,
    blockers: [],
  }
}

/**
 * The Roll faces a journey's committed boundaries make eligible.
 *
 * Only an available boundary with a next issue contributes a face, so the
 * asserted Roll pool is a projection of the recovery state the journey just
 * settled rather than a copy of the expected outcome.
 */
export function rollFacesFromState(state: RecoveryJourneyState): RollFace[] {
  const faces: RollFace[] = []
  for (const boundary of Object.values(state.boundaries)) {
    const next = boundary.next
    if (boundary.state !== 'available' || next == null) continue
    const issue = next.issue
    faces.push({
      threadId: boundary.thread_id,
      threadTitle: issue.thread_title,
      issueId: issue.issue_id,
      issueNumber: issue.issue_number,
    })
  }
  return faces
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
export function requestedIds(body: RecoveryJourneyRequestBody | null): number[] {
  return (body?.issue_ids ?? []).filter((id) => Number.isInteger(id))
}

/** A safe recovery request body carries only integer thread ids to be filtered downstream. */
export function requestedThreadIds(body: RecoveryJourneyRequestBody | null): number[] {
  return (body?.thread_ids ?? []).filter((id) => Number.isInteger(id))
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
