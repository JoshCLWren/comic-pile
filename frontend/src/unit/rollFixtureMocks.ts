/**
 * Shared Roll fixture translation for unit suites (#6498).
 *
 * Several RollPage suites still describe their surface with one former
 * bootstrap-shaped fixture object. These helpers drive the scoped resource
 * mocks (die-state, eligible ids, cards), the browser snooze cookie, and
 * the browser-owned pending selection from that fixture so each suite does
 * not carry its own copy of the translation.
 */
import { readRollSnoozes, writeRollSnoozes } from '../services/api-roll'
import {
  clearAllRollPendingSelections,
  readRollPendingSelection,
  seedRollPendingSelectionFromOffer,
} from '../state/rollPendingSelection'
import type { JsonValue } from '../utils/runtimeChecks'

export interface RollFixtureThread {
  id: number
  title: string
  issue_id?: number | null
  issue_number?: string | number | null
  cover_image_url?: string | null
  [key: string]: JsonValue | undefined
}

export interface RollFixture {
  current_die?: number
  pending_thread_id?: number | null
  last_rolled_result?: number | null
  active_thread?: {
    id: number
    title: string
    issue_id?: number | null
    issue_number?: string | null
    next_issue_id?: number | null
    next_issue_number?: string | null
    issues_remaining?: number | null
    queue_position?: number | null
    total_issues?: number | null
    reading_progress?: string | null
    last_rolled_result?: number | null
  } | null
  roll_pool?: RollFixtureThread[]
  snoozed_threads?: RollFixtureThread[]
  pool_reason?: string
  [key: string]: JsonValue | RollFixtureThread[] | undefined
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
  // SAFETY: the scoped mocks are `never`-typed vi.mocked() hooks; this literal
  // is the exact die-state response shape that hook returns.
  mocks.dieState.mockReturnValue({
    data: { die, ladder: LADDER, default_die: 6, last_roll: null },
  } as never)
  // SAFETY: `never`-typed vi.mocked() hook accepts the eligible-ids response shape.
  mocks.eligible.mockReturnValue({
    data: {
      die,
      issue_ids: pool.map((thread) => thread.issue_id ?? thread.id),
      thread_ids: pool.map((thread) => thread.id),
      pool_reason: fixture.pool_reason ?? 'ready',
    },
  } as never)
  // SAFETY: `never`-typed vi.mocked() hook accepts the issue-cards response shape.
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
        issue_number: atMatches?.issue_number ?? (poolThread?.issue_number != null ? String(poolThread.issue_number) : null),
        next_issue_id: atMatches?.next_issue_id ?? null,
        next_issue_number: atMatches?.next_issue_number ?? null,
        result: fixture.last_rolled_result ?? atMatches?.last_rolled_result ?? null,
        issues_remaining: atMatches?.issues_remaining ?? null,
        queue_position: atMatches?.queue_position ?? null,
        total_issues: atMatches?.total_issues ?? null,
        reading_progress: atMatches?.reading_progress ?? null,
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
 * Tolerant payload one former-bootstrap mock accepts: the scoped fixture plus
 * the incidental query fields (`refetch`, `isPending`, ...) those suites still
 * pass. `JsonValue`-valued, not an open `unknown` dictionary.
 */
export interface BootstrapFixtureValue {
  data: RollFixture
  refetch?: () => Promise<BootstrapFixtureValue>
  isPending?: boolean
  isError?: boolean
  error?: Error | null
}

/** Drop-in replacement for the retired bootstrap mock. */
export interface BootstrapFixtureFake {
  mockReturnValue: (value: BootstrapFixtureValue) => void
  mockClear: () => void
}

/**
 * Drop-in replacement for the retired bootstrap mock: `mockReturnValue`
 * calls translate the fixture through `apply` instead of returning it.
 */
export function createBootstrapFixtureFake(apply: (fixture: RollFixture) => void): BootstrapFixtureFake {
  return {
    mockReturnValue: (value) => {
      apply(value.data)
    },
    mockClear: () => undefined,
  }
}

/** One scoped resource hook value shape driven by the parent-coverage harness. */
interface ScopedHookValue {
  isPending?: boolean
  isError?: boolean
  error?: Error | null
}

interface ParentRollResourceDeps {
  getFixture: () => RollFixture
  getHookValue: () => ScopedHookValue | null
  getDieOverride: () => ScopedHookValue | null
  getEligibleOverride: () => JsonValue | null
}

/**
 * Scoped resource hook implementations derived from a mutable fixture (the
 * parent-coverage harness): pending/cookie sync runs on every hook call,
 * die-state and eligible overrides win over fixture-derived returns, and a
 * pending/errored hook value suppresses fixture data.
 */
export function createParentRollResourceMocks(deps: ParentRollResourceDeps) {
  // SAFETY: the harness stores every override through the deps getters above,
  // which already narrow to the ScopedHookValue contract, so this re-read
  // cannot surface a foreign payload.
  const hookValue = (): ScopedHookValue | null => deps.getHookValue()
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
