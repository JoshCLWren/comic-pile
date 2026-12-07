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
}): Record<string, unknown> {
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
}): Record<string, unknown> {
  const seriesTitle = input.seriesTitle ?? SYNTHETIC_SERIES
  const issue = {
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
export function availableBoundary(threadId: number): Record<string, unknown> {
  return {
    thread_id: threadId,
    state: 'available',
    summary: 'Available now',
    next: null,
    blockers: [],
  }
}

/** Reading List reader payload whose authored order disagrees with numbering. */
export function syntheticReadingListReader(
  listId: number,
  name: string,
): ReadingListReader {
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
  boundaries: Record<number, Record<string, unknown>>
  /** Issue-card projections keyed by issue id. */
  cards: Record<number, Record<string, unknown>>
  /** Reading-graph status response. */
  graph: Record<string, unknown>
  /** ComicVine volume offered by the search stub. */
  comicvineVolume: Record<string, unknown> | null
  /** ComicVine issue candidates offered for the selected volume. */
  comicvineIssues: Record<string, unknown>[]
  /** Series-mapping preview response for the Queue Map series dialog. */
  mappingPreview: Record<string, unknown> | null
  /** Detected duplicate groups. */
  duplicateGroups: Record<string, unknown>[]
  /** Duplicate reconciliation preview response. */
  duplicatePreview: Record<string, unknown> | null
  /** Persisted bulk read operations discoverable from History. */
  bulkOperations: Array<{ threadId: number; operation: Record<string, unknown> }>
  identityConfirmations: number
  seriesMappingCommits: Array<{ approvedRowIds: string[] }>
  duplicateApplies: number
  duplicateUndos: number
  repairPreviews: number
  repairApplies: number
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

/** A healthy graph response a repair leaves behind. */
export function repairedGraphShape(): Record<string, unknown> {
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

export function requestedIds(body: unknown): number[] {
  const ids = (body as { issue_ids?: unknown }).issue_ids
  return Array.isArray(ids) ? ids.filter((id): id is number => typeof id === 'number') : []
}

export function requestedThreadIds(body: unknown): number[] {
  const ids = (body as { thread_ids?: unknown }).thread_ids
  return Array.isArray(ids) ? ids.filter((id): id is number => typeof id === 'number') : []
}

/**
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
