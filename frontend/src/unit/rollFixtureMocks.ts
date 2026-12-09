/**
 * Shared Roll fixture translation for unit suites (#6498).
 *
 * Several RollPage suites still describe their surface with one former
 * bootstrap-shaped fixture object. These helpers drive the scoped resource
 * mocks (die-state, eligible ids, cards), the browser snooze cookie, and
 * the browser-owned pending selection from that fixture so each suite does
 * not carry its own copy of the translation.
 */
import { fireEvent, screen } from '@testing-library/react'
import { readRollSnoozes, writeRollSnoozes } from '../services/api-roll'
import { isString } from '../utils/runtimeChecks'
import {
  clearAllRollPendingSelections,
  readRollPendingSelection,
  seedRollPendingSelectionFromOffer,
} from '../state/rollPendingSelection'

export interface RollFixtureThread {
  id: number
  title: string
  issue_id?: number | null
  issue_number?: string | number | null
  cover_image_url?: string | null
}

export interface RollFixtureActiveThread extends RollFixtureThread {
  next_issue_id?: number | null
  next_issue_number?: string | null
  issues_remaining?: number | null
  queue_position?: number | null
  total_issues?: number | null
  reading_progress?: string | number | null
  last_rolled_result?: number | null
  result?: number | null
}

export interface RollFixture {
  current_die?: number
  manual_die?: number | null
  pending_thread_id?: number | null
  last_rolled_result?: number | null
  active_thread?: RollFixtureActiveThread | null
  roll_pool?: RollFixtureThread[]
  snoozed_threads?: RollFixtureThread[]
  snoozed_count?: number
  pool_reason?: string
}

/** Value a former bootstrap mock returns around the fixture: the retired
 * hook's loose surface reduced to the fields these suites actually drive. */
export interface RollFixtureMockValue {
  data: RollFixture
  refetch?: () => void
  isPending?: boolean
  isError?: boolean
  error?: Error | null
}

export interface RollFixtureMock {
  mockReturnValue: (value: RollFixtureMockValue) => void
  mockClear: () => void
}

interface ScopedMock {
  mockReturnValue: (value: never) => void
}

export interface RollScopedMocks {
  dieState: ScopedMock
  eligible: ScopedMock
  cards: ScopedMock
}

const LADDER = [2, 4, 6, 8, 10, 12, 20]

/**
 * Drive scoped resource mocks plus cookie/pending seeding from one fixture.
 * Session metadata only describes the pending offer when it names the same
 * thread; otherwise the pool face owns the pending identity.
 */
export function applyRollFixtureToMocks(fixture: RollFixture, mocks: RollScopedMocks): void {
  const die = fixture.current_die ?? 6
  const pool = fixture.roll_pool ?? []
  // SAFETY: the mocked scoped hooks return these domain fixtures instead of real query results.
  mocks.dieState.mockReturnValue({
    data: { die, ladder: LADDER, default_die: 6, last_roll: null },
  } as never)
  // SAFETY: the mocked scoped hooks return these domain fixtures instead of real query results.
  mocks.eligible.mockReturnValue({
    data: {
      die,
      issue_ids: pool.map((thread) => thread.issue_id ?? thread.id),
      thread_ids: pool.map((thread) => thread.id),
      pool_reason: fixture.pool_reason ?? 'ready',
    },
  } as never)
  // SAFETY: the mocked scoped hooks return these domain fixtures instead of real query results.
  mocks.cards.mockReturnValue({
    data: {
      items: pool.map((thread) => ({
        issue_id: thread.issue_id ?? thread.id,
        thread_id: thread.id,
        thread_title: thread.title,
        issue_number: String(thread.issue_number ?? '1'),
        status: 'unread',
        has_confirmed_identity: false,
        mapping_state: 'unresolved',
        cover_image_url: thread.cover_image_url ?? null,
      })),
    },
  } as never)
  writeRollSnoozes((fixture.snoozed_threads ?? []).map((thread) => thread.id))
  syncRollPendingFromFixture(fixture)
}

/**
 * Keep the browser-owned pending selection and snooze cookie in sync with a
 * fixture the test mutates. Guarded so render-time calls stay idempotent.
 */
export function syncRollPendingFromFixture(fixture: RollFixture): void {
  const pendingId = fixture.pending_thread_id
  const at = fixture.active_thread
  const atMatches = at?.id === pendingId ? at : null
  const poolThread = (fixture.roll_pool ?? []).find((thread) => thread.id === pendingId)
  if (pendingId) {
    const current = readRollPendingSelection(null)
    const desiredIssueId = atMatches?.issue_id ?? poolThread?.issue_id ?? null
    const desiredTitle = atMatches?.title ?? poolThread?.title ?? null
    if (
      current?.threadId !== pendingId
      || current?.issueId !== desiredIssueId
      || (desiredTitle != null && current?.title !== desiredTitle)
    ) {
      seedRollPendingSelectionFromOffer(null, {
        thread_id: pendingId,
        title: desiredTitle,
        issue_id: desiredIssueId,
        issue_number: atMatches?.issue_number != null
          ? String(atMatches.issue_number)
          : (poolThread?.issue_number != null ? String(poolThread.issue_number) : null),
        next_issue_id: atMatches?.next_issue_id ?? null,
        next_issue_number: atMatches?.next_issue_number ?? null,
        result: fixture.last_rolled_result ?? atMatches?.last_rolled_result ?? null,
        issues_remaining: atMatches?.issues_remaining ?? null,
        queue_position: atMatches?.queue_position ?? null,
        total_issues: atMatches?.total_issues ?? null,
        reading_progress: isString(atMatches?.reading_progress) ? atMatches.reading_progress : null,
      })
    }
  } else if (readRollPendingSelection(null)) {
    clearAllRollPendingSelections()
  }
  const snoozedIds = (fixture.snoozed_threads ?? []).map((thread) => thread.id)
  if (JSON.stringify(readRollSnoozes()) !== JSON.stringify(snoozedIds)) {
    writeRollSnoozes(snoozedIds)
  }
}

/**
 * Drop-in replacement for the retired bootstrap mock: `mockReturnValue`
 * calls translate the fixture through `apply` instead of returning it.
 */
export function createBootstrapFixtureFake(apply: (fixture: RollFixture) => void): RollFixtureMock {
  return {
    mockReturnValue: (value) => {
      apply(value.data)
    },
    mockClear: () => undefined,
  }
}

export interface ParentDieStateOverride {
  data: { die: number; ladder: number[]; default_die: number; last_roll: null }
  isError?: boolean
  isPending?: boolean
  error?: Error | null
}

export interface ParentEligibleOverride {
  data: { die: number; issue_ids: number[]; thread_ids: number[]; pool_reason: string }
  isError?: boolean
  isPending?: boolean
  error?: Error | null
}

export interface ParentRollHookValue {
  data?: RollFixture
  refetch?: () => void
  isPending?: boolean
  isError?: boolean
  error?: Error | null
}

interface ParentRollResourceDeps {
  getFixture: () => RollFixture
  getHookValue: () => ParentRollHookValue | null
  getDieOverride: () => ParentDieStateOverride | null
  getEligibleOverride: () => ParentEligibleOverride | null
}

/**
 * Scoped resource hook implementations derived from a mutable fixture (the
 * parent-coverage harness): pending/cookie sync runs on every hook call,
 * die-state and eligible overrides win over fixture-derived returns, and a
 * pending/errored hook value suppresses fixture data.
 */
export function createParentRollResourceMocks(deps: ParentRollResourceDeps) {
  const hookValue = () => deps.getHookValue()
  return {
    useRollDieState: () => {
      syncRollPendingFromFixture(deps.getFixture())
      const override = deps.getDieOverride()
      if (override) return override
      const fixture = deps.getFixture()
      const value = hookValue()
      return {
        data: fixture && !value?.isPending && !value?.isError
          ? { die: fixture.current_die ?? 6, ladder: LADDER, default_die: 6, last_roll: null }
          : undefined,
        isPending: value?.isPending ?? false,
        isError: value?.isError ?? false,
        error: value?.error ?? null,
        failureCount: value?.isError ? 1 : 0,
        isSuccess: !value?.isPending && !value?.isError,
      }
    },
    useRollEligibleIssueIds: () => {
      syncRollPendingFromFixture(deps.getFixture())
      const override = deps.getEligibleOverride()
      if (override) return override
      const fixture = deps.getFixture()
      const value = hookValue()
      const pool = fixture.roll_pool ?? []
      return {
        data: fixture && !value?.isPending && !value?.isError
          ? {
              die: fixture.current_die ?? 6,
              issue_ids: pool.map((thread) => thread.issue_id ?? thread.id * 100),
              thread_ids: pool.map((thread) => thread.id),
              pool_reason: fixture.pool_reason ?? 'ready',
            }
          : undefined,
        isPending: value?.isPending ?? false,
        isError: value?.isError ?? false,
        error: value?.error ?? null,
        failureCount: value?.isError ? 1 : 0,
        isSuccess: !value?.isPending && !value?.isError,
      }
    },
    useRollIssueCards: () => {
      const pool = deps.getFixture().roll_pool ?? []
      return {
        data: {
          items: pool.map((thread) => ({
            issue_id: thread.issue_id ?? thread.id * 100,
            thread_id: thread.id,
            thread_title: thread.title,
            issue_number: String(thread.issue_number ?? '1'),
            status: 'unread',
            has_confirmed_identity: false,
            mapping_state: 'unresolved',
            cover_image_url: null,
          })),
        },
        isPending: false,
        isFetching: false,
        isError: false,
      }
    },
  }
}

/**
 * A rating workspace is reachable from a real pending random Roll offer, not
 * from an intentional manual Read Now action (#5525). Seeds the fixture and the
 * browser-owned selection the successful offer would write (#6493), then taps
 * the dice so the suite can drive the pending rating surface.
 */
export function enterPendingRollRating(fixture: RollFixture): void {
  fixture.pending_thread_id = 1
  fixture.active_thread ??= {
    id: 1, title: 'Saga', issues_remaining: 2,
    queue_position: 1, total_issues: 10, issue_id: 11,
    issue_number: '2', next_issue_id: 12, next_issue_number: '3',
    result: 3,
  }
  const at = fixture.active_thread ?? {}
  seedRollPendingSelectionFromOffer(null, {
    thread_id: 1, title: at.title ?? 'Saga', issue_id: at.issue_id ?? 11,
    issue_number: at.issue_number != null ? String(at.issue_number) : '2',
    next_issue_id: at.next_issue_id ?? 12,
    next_issue_number: at.next_issue_number ?? '3', result: at.result ?? fixture.last_rolled_result ?? 3,
    issues_remaining: at.issues_remaining ?? 2, queue_position: at.queue_position ?? 1,
    total_issues: at.total_issues === undefined ? 10 : at.total_issues,
    reading_progress: isString(at.reading_progress) ? at.reading_progress : null,
  })
  fireEvent.click(screen.getByRole('button', { name: 'Roll the dice' }))
}
