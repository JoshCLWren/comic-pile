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
function repairedGraph(): Record<string, unknown> {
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

function requestedIds(body: unknown): number[] {
  const ids = (body as { issue_ids?: unknown }).issue_ids
  return Array.isArray(ids) ? ids.filter((id): id is number => typeof id === 'number') : []
}

function requestedThreadIds(body: unknown): number[] {
  const ids = (body as { thread_ids?: unknown }).thread_ids
  return Array.isArray(ids) ? ids.filter((id): id is number => typeof id === 'number') : []
}

/**
 * Bind one bounded synthetic route per recovery endpoint.
 *
 * Routes are registered most-specific-last so Playwright's reverse-order
 * matching keeps the undo sub-paths ahead of their parent collection routes.
 */
export async function installRecoveryJourneyApi(
  page: Page,
  state: RecoveryJourneyState,
): Promise<void> {
  await page.route('**/api/v2/reading-boundaries**', async (route) => {
    if (route.request().method() !== 'POST') return route.continue()
    const threads: Record<string, unknown> = {}
    for (const threadId of requestedThreadIds(route.request().postDataJSON())) {
      threads[String(threadId)] = state.boundaries[threadId] ?? availableBoundary(threadId)
    }
    return route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ evaluator: 'enabled', threads }) })
  })

  await page.route('**/api/v2/issues/cards**', async (route) => {
    if (route.request().method() !== 'POST') return route.continue()
    const items = requestedIds(route.request().postDataJSON()).map((issueId) => state.cards[issueId]).filter(Boolean)
    return route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ items }) })
  })

  await page.route('**/api/v2/reading-graph**', async (route) => {
    if (route.request().method() !== 'GET') return route.continue()
    return route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(state.graph) })
  })

  await page.route('**/api/v2/reading-graph/repairs**', async (route) => {
    const body = route.request().postDataJSON() as { confirm?: boolean }
    if (body.confirm !== true) {
      state.repairPreviews += 1
      return route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          applied: false,
          graph: state.graph,
          removed: 'Preview: the stored ordering rule would be removed. Nothing is saved yet.',
          status_after: 'ok',
          status_before: state.graph.status ?? 'cycle',
        }),
      })
    }
    state.repairApplies += 1
    state.graph = repairedGraph()
    return route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({
        applied: true,
        graph: state.graph,
        removed: 'Removed the stored ordering rule that formed the cycle.',
        status_after: 'ok',
        status_before: 'cycle',
      }),
    })
  })

  await page.route('**/api/v2/comicvine/search/series**', async (route) => {
    const volume = state.comicvineVolume ?? {
      comicvine_volume_id: 77001,
      name: SYNTHETIC_SERIES,
      publisher: 'Synthetic Press',
      start_year: 2024,
      issue_count: 2,
      site_detail_url: null,
      image_url: null,
    }
    return route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({ query: 'synthetic', results: [volume], total_available: 1, offset: 0, limit: 20, has_more: false }),
    })
  })

  await page.route('**/api/v2/comicvine/issues/*/identity**', async (route) => {
    const confirmed = state.identityConfirmations > 0
    const issueId = Number(new URL(route.request().url()).pathname.split('/').slice(-2)[0])
    return route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({
        issue_id: issueId,
        thread_id: 0,
        thread_title: SYNTHETIC_SERIES,
        has_confirmed_identity: confirmed,
        comicvine_issue_id: confirmed ? '88001' : null,
        confirmed_mappings: [],
        candidate_mappings: [],
        has_unresolved: false,
      }),
    })
  })

  await page.route('**/api/v2/comicvine/series/*/issues**', async (route) =>
    route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({
        comicvine_volume_id: 77001,
        series_name: SYNTHETIC_SERIES,
        issues: state.comicvineIssues,
      }),
    }),
  )

  await page.route('**/api/v2/comicvine/issues/*/identity:confirm**', async (route) => {
    state.identityConfirmations += 1
    const issueId = Number(new URL(route.request().url()).pathname.split('/').slice(-2)[0])
    return route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({
        issue_id: issueId,
        thread_id: 0,
        thread_title: SYNTHETIC_SERIES,
        has_confirmed_identity: true,
        comicvine_issue_id: '88001',
        confirmed_mappings: [],
        candidate_mappings: [],
        has_unresolved: false,
      }),
    })
  })

  await page.route('**/api/v2/seriesMappings:preview**', async (route) =>
    route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify(state.mappingPreview ?? { preview_token: null, scope: { status: 'unavailable' } }),
    }),
  )

  await page.route('**/api/v2/series-mapping-commits**', async (route) => {
    const body = route.request().postDataJSON() as { approved_row_ids?: unknown }
    const approvedRowIds = Array.isArray(body.approved_row_ids)
      ? body.approved_row_ids.filter((id): id is string => typeof id === 'string')
      : []
    state.seriesMappingCommits.push({ approvedRowIds })
    return route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({
        idempotency_key: 'synthetic-mapping',
        confirmed_issue_ids: [9101],
        already_confirmed_issue_ids: [],
        needs_review_issue_ids: [9102],
        hydration_queued_issue_ids: [],
        series_mapping: {
          provider: 'comicvine',
          external_id: '77001',
          status: 'confirmed',
          evidence_source: 'reader',
        },
      }),
    })
  })

  await page.route('**/api/v2/issue-duplicate-reconciliation/detect**', async (route) =>
    route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({ groups: state.duplicateGroups }),
    }),
  )

  await page.route('**/api/v2/issue-duplicate-reconciliation/preview**', async (route) =>
    route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify(state.duplicatePreview ?? { can_apply: false, warnings: [], actions: [] }),
    }),
  )

  await page.route('**/api/v2/issue-duplicate-reconciliation/apply**', async (route) => {
    state.duplicateApplies += 1
    return route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({ reconciliation_id: 4242, undo_snapshot_id: 777, merged_issue_ids: [] }),
    })
  })

  await page.route('**/api/v2/issue-duplicate-reconciliation/undo**', async (route) => {
    state.duplicateUndos += 1
    return route.fulfill({ status: 200, contentType: 'application/json', body: '{}' })
  })

  await page.route('**/api/v2/issue-read-operations/*/**', async (route) => {
    const match = /\/issue-read-operations\/(\d+)(\/undo)?$/.exec(new URL(route.request().url()).pathname)
    const operationId = match ? Number(match[1]) : null
    if (match?.[2] != null && route.request().method() === 'POST') {
      state.bulkUndos += 1
      const entry = state.bulkOperations.find((candidate) => Number(candidate.operation.id) === operationId)
      if (entry) entry.operation.undone_at = new Date().toISOString()
      return route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          operation: entry?.operation ?? { id: operationId },
          undone_issue_ids: [],
          skipped_issue_ids: [],
        }),
      })
    }
    const entry = state.bulkOperations.find((candidate) => Number(candidate.operation.id) === operationId)
    if (!entry) return route.fulfill({ status: 404, contentType: 'application/json', body: '{}' })
    return route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(entry.operation) })
  })
}

/**
 * Bind the Roll resources one eligibility assertion reads.
 *
 * The pool is served from the given faces so the reader is proven to land back
 * on Roll with exactly the comics the recovery action made (or kept) eligible.
 */
export async function installSyntheticRollPool(page: Page, faces: readonly RollFace[]): Promise<void> {
  await page.route('**/api/v2/roll/die-state**', async (route) =>
    route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({ die: 6, default_die: 6, ladder: [2, 4, 6, 8, 10, 12, 20], last_roll: null }),
    }),
  )
  await page.route('**/api/v2/roll/eligible-issue-ids**', async (route) =>
    route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({
        die: 6,
        thread_ids: faces.map((face) => face.threadId),
        issue_ids: faces.map((face) => face.issueId),
        pool_reason: faces.length > 0 ? 'ready' : 'empty',
      }),
    }),
  )
  await page.route('**/api/v2/issues/cards**', async (route) => {
    const items = requestedIds(route.request().postDataJSON())
      .map((issueId) => faces.find((face) => face.issueId === issueId))
      .filter((face): face is RollFace => face != null)
      .map((face) =>
        syntheticIssueCard({
          issueId: face.issueId,
          threadId: face.threadId,
          threadTitle: face.threadTitle,
          issueNumber: face.issueNumber,
        }),
      )
    return route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ items }) })
  })
  await page.route('**/api/v2/roll/bootstrap**', async (route) =>
    route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({
        session_id: 1,
        user_id: 1,
        current_die: 6,
        manual_die: null,
        pending_thread_id: null,
        last_rolled_result: null,
        session_mode: 'warm',
        active_thread: null,
        bandwidth: null,
        pool_reason: faces.length > 0 ? 'ready' : 'empty',
        last_read: null,
        snoozed_threads: [],
        snoozed_count: 0,
        rollable: faces.map((face, index) => ({
          thread: {
            id: face.threadId,
            title: face.threadTitle,
            issues_remaining: 1,
            queue_position: index + 1,
            issue_id: face.issueId,
            issue_number: face.issueNumber,
            next_issue_id: face.issueId,
            next_issue_number: face.issueNumber,
            total_issues: 1,
            reading_progress: null,
            tags: [],
          },
          issue: { id: face.issueId, number: face.issueNumber },
          routes: [],
          overflow_routes_count: 0,
        })),
      }),
    }),
  )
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