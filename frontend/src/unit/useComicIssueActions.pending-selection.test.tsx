/**
 * #6494 — a Queue read/rating clears the browser-owned Roll pending selection.
 *
 * `useComicIssueActions` is the single direct-issue write path behind every
 * manual reading surface, including the Queue's "Read & Rate" panel. A
 * committed read or rating of the exact issue the reader rolled clears the
 * browser-owned selection (#6493), so the Roll page and a second tab stop
 * offering it too. Every other direct write leaves the selection alone.
 */
import { act, renderHook, waitFor } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { useComicIssueActions } from '../hooks/useComicIssueActions'
import { AuthContext, type AuthContextValue } from '../contexts/AuthContext'
import { cast } from '../utils/cast'
import {
  readRollPendingSelection,
  rollPendingSelectionStorageKey,
  useRollPendingSelection,
  writeRollPendingSelectionFromOffer,
} from '../state/rollPendingSelection'
import type { IssueReadRateResponse } from '../services/issueCardsApi'
import api from '../services/api'
import {
  installNetworkLedger,
  type LedgerResponse,
  type NetworkLedger,
} from '../test/network-budget/requestLedger'
import type { RollResponse } from '../types'

const PENDING_USER_ID = 5
const PENDING_THREAD_ID = 7
const PENDING_ISSUE_ID = 700
const OTHER_ISSUE_ID = 999

/** The signed-in reader whose partition the pending selection is written to. */
const AUTH_VALUE = cast<AuthContextValue>({
  authState: { status: 'authenticated', isLoading: false, user: { id: PENDING_USER_ID } },
  isAuthenticated: true,
  isLoading: false,
  user: { id: PENDING_USER_ID },
})

/** The direct read/rating write for the rolled issue, answered by the ledger. */
const PATCH_PENDING_ISSUE = `PATCH /api/v2/issues/${PENDING_ISSUE_ID}`
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let patchAnswer: LedgerResponse

/** How many direct read/rating writes reached the server. */
function patchCount(): number {
  return ledger.requests().filter(request => `${request.method} ${request.path}` === PATCH_PENDING_ISSUE).length
}

function readRateResponse(id: number): IssueReadRateResponse {
  // The direct-write response shape this hook consumes (issue + thread ids);
  // the full generated schema carries unrelated optional fields.
  return cast<IssueReadRateResponse>({
    issue: { issue_id: id, thread_id: PENDING_THREAD_ID },
    thread: { thread_id: PENDING_THREAD_ID, issues_remaining: 3 },
  })
}

function offerResponse(): RollResponse {
  return {
    thread_id: PENDING_THREAD_ID,
    title: 'Saga',
    issues_remaining: 3,
    queue_position: 2,
    die_size: 6,
    result: 4,
    offset: 0,
    snoozed_count: 0,
    issue_id: PENDING_ISSUE_ID,
    issue_number: '4',
    next_issue_id: 701,
    next_issue_number: '5',
    total_issues: 12,
    reading_progress: '25.0%',
  }
}

/**
 * The Roll page's view of the same partition: the reactive selection it renders
 * from plus the shared direct-issue write path the Queue's panel uses.
 */
function renderRollPageReader() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const Wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>
      <AuthContext.Provider value={AUTH_VALUE}>{children}</AuthContext.Provider>
    </QueryClientProvider>
  )
  return renderHook(
    () => ({
      selection: useRollPendingSelection(PENDING_USER_ID),
      actions: useComicIssueActions(PENDING_ISSUE_ID),
    }),
    { wrapper: Wrapper },
  )
}

/** Simulates the browser's cross-tab notification for a same-partition write. */
function announceToOtherTabs() {
  window.dispatchEvent(
    new StorageEvent('storage', { key: rollPendingSelectionStorageKey(PENDING_USER_ID) }),
  )
}

beforeEach(() => {
  localStorage.clear()
  patchAnswer = { data: readRateResponse(PENDING_ISSUE_ID) }
  ledger = installNetworkLedger(api, { handlers: { [PATCH_PENDING_ISSUE]: () => patchAnswer } })
})

afterEach(() => {
  expect(ledger.unhandled().filter(request => request !== 'GET /api/v2/auth/csrf')).toEqual([])
  api.defaults.adapter = originalAdapter
})

describe('a Queue read/rating clears the browser-owned Roll pending selection (#6494)', () => {
  it('clears it for the Roll page and a second tab when the exact issue is read and rated', async () => {
    act(() => {
      writeRollPendingSelectionFromOffer(PENDING_USER_ID, offerResponse())
    })
    const rollPage = renderRollPageReader()
    const secondTab = renderHook(() => useRollPendingSelection(PENDING_USER_ID))
    expect(rollPage.result.current.selection?.issueId).toBe(PENDING_ISSUE_ID)
    expect(secondTab.result.current?.issueId).toBe(PENDING_ISSUE_ID)

    await act(async () => {
      await rollPage.result.current.actions.markReadAndRate(4)
    })

    // The writing tab re-derives through its own event; the other tab hears the
    // storage event, so the Roll page and a second Queue/Roll tab both clear.
    await waitFor(() => expect(rollPage.result.current.selection).toBeNull())
    act(() => { announceToOtherTabs() })
    await waitFor(() => expect(secondTab.result.current).toBeNull())
    expect(readRollPendingSelection(PENDING_USER_ID)).toBeNull()
  })

  it('clears it for a rating-only correction of the same issue', async () => {
    act(() => {
      writeRollPendingSelectionFromOffer(PENDING_USER_ID, offerResponse())
    })
    const rollPage = renderRollPageReader()

    await act(async () => {
      await rollPage.result.current.actions.updateRating(3.5)
    })

    await waitFor(() => expect(rollPage.result.current.selection).toBeNull())
  })

  it('keeps it when a different issue is read or rated', async () => {
    act(() => {
      writeRollPendingSelectionFromOffer(PENDING_USER_ID, offerResponse())
    })
    const rollPage = renderRollPageReader()

    patchAnswer = { data: readRateResponse(OTHER_ISSUE_ID) }
    await act(async () => {
      await rollPage.result.current.actions.markReadAndRate(4)
    })

    await waitFor(() => expect(patchCount()).toBe(1))
    expect(rollPage.result.current.selection?.issueId).toBe(PENDING_ISSUE_ID)
  })

  it('keeps it when the read/rating write fails', async () => {
    act(() => {
      writeRollPendingSelectionFromOffer(PENDING_USER_ID, offerResponse())
    })
    const rollPage = renderRollPageReader()

    patchAnswer = { status: 503, data: { detail: 'unavailable' } }
    await act(async () => {
      await expect(rollPage.result.current.actions.markReadAndRate(4)).rejects.toMatchObject({
        response: { status: 503 },
      })
    })

    expect(rollPage.result.current.selection?.issueId).toBe(PENDING_ISSUE_ID)
  })

  it('keeps it for a mark-unread correction, which is not a read', async () => {
    act(() => {
      writeRollPendingSelectionFromOffer(PENDING_USER_ID, offerResponse())
    })
    const rollPage = renderRollPageReader()

    await act(async () => {
      await rollPage.result.current.actions.markUnread()
    })

    await waitFor(() => expect(patchCount()).toBe(1))
    expect(rollPage.result.current.selection?.issueId).toBe(PENDING_ISSUE_ID)
  })
})