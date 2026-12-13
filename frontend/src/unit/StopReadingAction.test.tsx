import type { ReactNode } from 'react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'

import StopReadingAction from '../components/StopReadingAction'
import { ComicIssueCard } from '../components/ComicIssueCard'
import type { HandlerMap, LedgerResponse, RecordedRequest } from '../test/network-budget/requestLedger'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'

/**
 * The real service singletons and axios interceptor pipeline run; only the
 * terminal transport is replaced by the network request ledger (#2407).
 * Responses are served by `METHOD /api/path` and assertions read the exact
 * requests the component sent — no module mocks.
 */

const SERIES_STOP_KEY = 'POST /api/v2/queue-exclusions:stopReadingSeries'
const SERIES_RESUME_KEY = 'POST /api/v2/queue-exclusions:resumeReadingSeries'
const AUTHORITY_PREVIEW_KEY = 'POST /api/v2/reading-lists/1000018/abandonment-previews'
const AUTHORITY_COMMIT_KEY = 'POST /api/v2/reading-lists/1000018/abandonments'
const AUTHORITY_RESTORE_KEY = 'DELETE /api/v2/reading-lists/1000018/abandonments/44'
const BRANCH_PREVIEW_KEY = 'POST /api/v2/reading-lists/1000008/abandonment-previews'
const BRANCH_COMMIT_KEY = 'POST /api/v2/reading-lists/1000008/abandonments'

function ids(start: number, count: number): number[] {
  return Array.from({ length: count }, (_, index) => start + index)
}

const bpStopResponse = {
  thread_id: 3186,
  scope: 'volume',
  collection_exclusion_id: 9,
  already_stopped: false,
  affected_thread_ids: [3186],
  excluded_thread_ids: [3186],
  abandoned_issue_ids: ids(5001, 12),
  affected_list_ids: [1000008],
  newly_skipped_entry_count: 4,
  bypassed_prerequisite_ids: [],
}

const bpResumeResponse = {
  thread_id: 3186,
  removed_scopes: ['volume'],
  volume_exclusion_retained: false,
  restored_thread_ids: [3186],
  list_skips_preserved: true,
}

const authorityPreview = {
  list_id: 1000018,
  list_name: 'The Authority',
  mode: 'whole_list',
  anchor_issue_id: null,
  scope_hash: 'hash-auth',
  affected_series_count: 18,
  unread_issue_count: 147,
  whole_series_count: 16,
  issue_scoped_count: 2,
  protected_series_count: 2,
  protected_issue_count: 20,
  affected_personal_lists: [
    { id: 1000018, name: 'The Authority', is_source: true, shared_issue_count: 0 },
    { id: 77, name: 'Elsewhere', is_source: false, shared_issue_count: 3 },
  ],
}

const authorityCommit = {
  id: 44,
  list_id: 1000018,
  mode: 'whole_list',
  anchor_issue_id: null,
  status: 'committed',
  scope_hash: 'hash-auth',
  queue_exclusion_group_id: 12,
  created_at: '2026-12-13T00:00:00Z',
  restored_at: null,
  idempotent: false,
  excluded_thread_ids: ids(2001, 18),
  excluded_issue_ids: ids(9001, 147),
  skipped_entry_ids: ids(7001, 127),
}

const branchPreview = {
  ...authorityPreview,
  list_id: 1000008,
  list_name: 'Ultimate Universe',
  mode: 'branch',
  anchor_issue_id: 6013,
  scope_hash: 'hash-branch',
  affected_series_count: 3,
  unread_issue_count: 9,
  whole_series_count: 3,
  issue_scoped_count: 0,
  protected_series_count: 0,
  protected_issue_count: 0,
  affected_personal_lists: [
    { id: 1000008, name: 'Ultimate Universe', is_source: true, shared_issue_count: 0 },
  ],
}

const branchCommit = {
  ...authorityCommit,
  id: 45,
  list_id: 1000008,
  mode: 'branch',
  anchor_issue_id: 6013,
  excluded_thread_ids: ids(3001, 3),
  excluded_issue_ids: ids(9501, 9),
  skipped_entry_ids: ids(7501, 9),
}

let transport: ReadingListTransport
let handlers: HandlerMap
let resolveHeldCommit: (() => void) | null
let seriesCommitAttempts: number

function renderWithClient(ui: ReactNode) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  return render(<QueryClientProvider client={client}>{ui}</QueryClientProvider>)
}

function renderSeries() {
  return renderWithClient(
    <StopReadingAction intent="series" threadId={3186} title="Ultimate Black Panther" />,
  )
}

function renderWholeList() {
  return renderWithClient(
    <StopReadingAction intent="whole_list" listId={1000018} listName="The Authority" />,
  )
}

interface ThreadRequestBody {
  thread_id: number
}

interface AbandonmentRequestBody {
  mode: string
  anchor_issue_id?: number
  expected_scope_hash?: string
}

function threadBody(request: RecordedRequest): ThreadRequestBody {
  return jsonBody<ThreadRequestBody>(request)
}

function abandonmentBody(request: RecordedRequest): AbandonmentRequestBody {
  return jsonBody<AbandonmentRequestBody>(request)
}

beforeEach(() => {
  resolveHeldCommit = null
  seriesCommitAttempts = 0
  handlers = {
    [SERIES_STOP_KEY]: () => ({ data: bpStopResponse }),
    [SERIES_RESUME_KEY]: () => ({ data: bpResumeResponse }),
    [AUTHORITY_PREVIEW_KEY]: () => ({ data: authorityPreview }),
    [AUTHORITY_COMMIT_KEY]: () => ({ data: authorityCommit }),
    [AUTHORITY_RESTORE_KEY]: () => ({ data: { ...authorityCommit, status: 'restored' } }),
    [BRANCH_PREVIEW_KEY]: () => ({ data: branchPreview }),
    [BRANCH_COMMIT_KEY]: () => ({ data: branchCommit }),
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  transport.restore()
})

describe('StopReadingAction (series)', () => {
  it('summarizes the stop compactly and commits exactly once through the canonical operation', async () => {
    transport.handlers[SERIES_STOP_KEY] = () =>
      new Promise<LedgerResponse>((resolve) => {
        resolveHeldCommit = () => resolve({ data: bpStopResponse })
      })
    const user = userEvent.setup()
    renderSeries()

    await user.click(screen.getByRole('button', { name: 'Stop reading Ultimate Black Panther' }))
    const dialog = await screen.findByTestId('stop-reading-dialog')
    expect(within(dialog).getByText(/Its unread issues will leave your Queue and Roll pool/)).toBeInTheDocument()
    expect(within(dialog).getByText(/Other series and their order stay as they are/)).toBeInTheDocument()
    expect(within(dialog).getByText(/Nothing is marked read/)).toBeInTheDocument()
    // No per-issue dependency dump or scrollable issue list in our content:
    // the shared Modal body owns viewport-bounded scrolling, but the
    // confirmation itself is one compact summary with both actions.
    expect(within(dialog).queryAllByRole('listitem')).toHaveLength(0)
    expect(within(dialog).getByTestId('stop-reading-content').className).not.toContain('overflow-y-auto')
    expect(within(dialog).getByRole('button', { name: 'Cancel' })).toBeInTheDocument()
    // Opening the confirmation alone sends nothing.
    expect(transport.calls(SERIES_STOP_KEY)).toHaveLength(0)

    const confirm = within(dialog).getByTestId('confirm-stop-reading')
    await user.click(confirm)
    await user.click(confirm)
    await waitFor(() => expect(transport.calls(SERIES_STOP_KEY)).toHaveLength(1))
    expect(threadBody(transport.calls(SERIES_STOP_KEY)[0])).toEqual({ thread_id: 3186 })

    resolveHeldCommit?.()
    expect(await screen.findByText(/Stopped reading Ultimate Black Panther\. 12 unread issues left/)).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Restore' }))
    await waitFor(() => expect(transport.calls(SERIES_RESUME_KEY)).toHaveLength(1))
    expect(threadBody(transport.calls(SERIES_RESUME_KEY)[0])).toEqual({ thread_id: 3186 })
    expect(await screen.findByText(/Restored\. The series is back in your Queue/)).toBeInTheDocument()
  })

  it('sends nothing on cancel', async () => {
    const user = userEvent.setup()
    renderSeries()
    await user.click(screen.getByRole('button', { name: 'Stop reading Ultimate Black Panther' }))
    const dialog = await screen.findByTestId('stop-reading-dialog')
    await user.click(await within(dialog).findByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(screen.queryByTestId('stop-reading-dialog')).not.toBeInTheDocument())
    expect(transport.calls(SERIES_STOP_KEY)).toHaveLength(0)
  })

  it('drops exactly Ultimate Black Panther #13–24 while other titles remain (#6746)', async () => {
    // The synthetic Ultimate list: issues #13 onward are the unread tail while
    // #1–12 are already read, and every other series stays in order.
    const blackPanther13to24 = Array.from({ length: 12 }, (_, index) => 13 + index)
    transport.handlers[SERIES_STOP_KEY] = () => ({
      data: {
        ...bpStopResponse,
        affected_thread_ids: [3186],
        excluded_thread_ids: [3186],
        abandoned_issue_ids: blackPanther13to24,
        newly_skipped_entry_count: 12,
      },
    })
    const user = userEvent.setup()
    renderSeries()
    await user.click(screen.getByRole('button', { name: 'Stop reading Ultimate Black Panther' }))
    const dialog = await screen.findByTestId('stop-reading-dialog')
    await user.click(within(dialog).getByTestId('confirm-stop-reading'))
    expect(
      await screen.findByText(
        /Stopped reading Ultimate Black Panther\. 12 unread issues left your Queue and Roll pool; other series stay in order/,
      ),
    ).toBeInTheDocument()
    // Exact publishing-series identity, never a fuzzy title exclusion.
    expect(threadBody(transport.calls(SERIES_STOP_KEY)[0])).toEqual({ thread_id: 3186 })
  })

  it('reports the already-stopped state without a restore offer', async () => {
    transport.handlers[SERIES_STOP_KEY] = () => ({
      data: { ...bpStopResponse, already_stopped: true, abandoned_issue_ids: [], excluded_thread_ids: [] },
    })
    const user = userEvent.setup()
    renderSeries()
    await user.click(screen.getByRole('button', { name: 'Stop reading Ultimate Black Panther' }))
    const dialog = await screen.findByTestId('stop-reading-dialog')
    await user.click(within(dialog).getByTestId('confirm-stop-reading'))
    expect(await screen.findByText(/Already stopped/)).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Restore' })).not.toBeInTheDocument()
  })

  it('keeps the dialog open on failure, then retries once', async () => {
    transport.handlers[SERIES_STOP_KEY] = () => {
      seriesCommitAttempts += 1
      return seriesCommitAttempts === 1
        ? { status: 409, data: { detail: 'Scope changed since preview' } }
        : { data: bpStopResponse }
    }
    const user = userEvent.setup()
    renderSeries()
    await user.click(screen.getByRole('button', { name: 'Stop reading Ultimate Black Panther' }))
    const dialog = await screen.findByTestId('stop-reading-dialog')
    await user.click(within(dialog).getByTestId('confirm-stop-reading'))
    expect(await within(dialog).findByRole('alert')).toHaveTextContent(/Scope changed/)
    await user.click(within(dialog).getByTestId('confirm-stop-reading'))
    await waitFor(() => expect(transport.calls(SERIES_STOP_KEY)).toHaveLength(2))
    expect(await screen.findByText(/Stopped reading Ultimate Black Panther/)).toBeInTheDocument()
  })
})

describe('StopReadingAction (whole list / branch)', () => {
  it('summarizes Authority-scale abandonment from the server preview and restores by operation', async () => {
    const user = userEvent.setup()
    renderWholeList()

    await user.click(screen.getByRole('button', { name: 'Abandon remaining list' }))
    const dialog = await screen.findByTestId('stop-reading-dialog')
    expect(await within(dialog).findByText(/18 series · 147 unread issues will stop/)).toBeInTheDocument()
    // Mixed scope is named from the server preview, not collapsed into the totals:
    // whole-series stops everywhere, issue-scoped stops only in this list.
    expect(
      within(dialog).getByText(
        /Scope: 16 series stop everywhere \(whole-series\) · 2 series stop only in this list \(issue-scoped\)/,
      ),
    ).toBeInTheDocument()
    expect(within(dialog).getByText(/also in another active commitment \(Elsewhere\)/)).toBeInTheDocument()
    expect(within(dialog).getByText(/Those stay protected/)).toBeInTheDocument()
    expect(within(dialog).getByText(/20 unread issues in those series stay protected/)).toBeInTheDocument()
    // The concise choice the preview supports: proceed here only, or Cancel.
    expect(within(dialog).getByText(/Cancel to change nothing/)).toBeInTheDocument()
    expect(within(dialog).getByTestId('confirm-stop-reading')).toHaveTextContent('Stop in this list only')
    expect(transport.calls(AUTHORITY_PREVIEW_KEY)).toHaveLength(1)
    expect(abandonmentBody(transport.calls(AUTHORITY_PREVIEW_KEY)[0])).toEqual({
      mode: 'whole_list',
    })

    await user.click(within(dialog).getByTestId('confirm-stop-reading'))
    await waitFor(() => expect(transport.calls(AUTHORITY_COMMIT_KEY)).toHaveLength(1))
    expect(abandonmentBody(transport.calls(AUTHORITY_COMMIT_KEY)[0])).toEqual({
      mode: 'whole_list',
      expected_scope_hash: 'hash-auth',
    })
    expect(await screen.findByText(/Abandoned the remaining The Authority\. 18 series and 147 unread issues stopped/)).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Restore' }))
    await waitFor(() => expect(transport.calls(AUTHORITY_RESTORE_KEY)).toHaveLength(1))
    expect(await screen.findByText(/Restored\. The abandoned list participation is back/)).toBeInTheDocument()
  })

  it('shows the already-stopped preview without a confirm action', async () => {
    transport.handlers[AUTHORITY_PREVIEW_KEY] = () => ({
      data: { ...authorityPreview, unread_issue_count: 0, affected_series_count: 0 },
    })
    const user = userEvent.setup()
    renderWholeList()
    await user.click(screen.getByRole('button', { name: 'Abandon remaining list' }))
    const dialog = await screen.findByTestId('stop-reading-dialog')
    expect(await within(dialog).findByText(/Already stopped/)).toBeInTheDocument()
    expect(within(dialog).queryByTestId('confirm-stop-reading')).not.toBeInTheDocument()
    expect(transport.calls(AUTHORITY_COMMIT_KEY)).toHaveLength(0)
  })

  it('refetches the preview after a rejected commit and retries with the fresh scope hash', async () => {
    // First preview: hash-auth / 147 unread. The server then rejects that
    // hash as stale; the refetched preview is hash-auth-v2 / 140 unread and
    // only a commit carrying the fresh hash succeeds. A stub that ignored
    // expected_scope_hash (the old test) could not prove this.
    let previewCalls = 0
    transport.handlers[AUTHORITY_PREVIEW_KEY] = () => {
      previewCalls += 1
      return previewCalls === 1
        ? { data: authorityPreview }
        : { data: { ...authorityPreview, scope_hash: 'hash-auth-v2', unread_issue_count: 140 } }
    }
    transport.handlers[AUTHORITY_COMMIT_KEY] = (request) =>
      abandonmentBody(request).expected_scope_hash === 'hash-auth-v2'
        ? { data: authorityCommit }
        : { status: 409, data: { detail: 'Scope changed since preview' } }
    const user = userEvent.setup()
    renderWholeList()
    await user.click(screen.getByRole('button', { name: 'Abandon remaining list' }))
    const dialog = await screen.findByTestId('stop-reading-dialog')
    await user.click(await within(dialog).findByTestId('confirm-stop-reading'))
    expect(await within(dialog).findByRole('alert')).toHaveTextContent(/Scope changed since preview/)
    // The failed commit refetched the preview; confirm stays disabled while
    // that refetch is in flight, then the fresh summary is what shows.
    await waitFor(() => expect(transport.calls(AUTHORITY_PREVIEW_KEY)).toHaveLength(2))
    await waitFor(() =>
      expect(within(dialog).getByTestId('confirm-stop-reading')).toBeEnabled(),
    )
    expect(within(dialog).getByText(/140 unread issues will stop/)).toBeInTheDocument()
    expect(abandonmentBody(transport.calls(AUTHORITY_COMMIT_KEY)[0]).expected_scope_hash).toBe(
      'hash-auth',
    )

    await user.click(within(dialog).getByTestId('confirm-stop-reading'))
    await waitFor(() => expect(transport.calls(AUTHORITY_COMMIT_KEY)).toHaveLength(2))
    expect(abandonmentBody(transport.calls(AUTHORITY_COMMIT_KEY)[1]).expected_scope_hash).toBe(
      'hash-auth-v2',
    )
    expect(
      await screen.findByText(/Abandoned the remaining The Authority\. 18 series and 147 unread issues stopped/),
    ).toBeInTheDocument()
  })

  it('branch abandonment targets the exact anchor issue', async () => {
    const user = userEvent.setup()
    renderWithClient(
      <StopReadingAction
        intent="branch"
        listId={1000008}
        listName="Ultimate Universe"
        anchorIssueId={6013}
        anchorLabel="Ultimate Black Panther #13"
      />,
    )
    await user.click(screen.getByRole('button', { name: 'Abandon downstream branch' }))
    const dialog = await screen.findByTestId('stop-reading-dialog')
    expect(await within(dialog).findByText(/from Ultimate Black Panther #13 onward/)).toBeInTheDocument()
    await user.click(within(dialog).getByTestId('confirm-stop-reading'))
    await waitFor(() => expect(transport.calls(BRANCH_COMMIT_KEY)).toHaveLength(1))
    expect(abandonmentBody(transport.calls(BRANCH_COMMIT_KEY)[0])).toEqual({
      mode: 'branch',
      anchor_issue_id: 6013,
      expected_scope_hash: 'hash-branch',
    })
    expect(await screen.findByText(/Abandoned the downstream branch in Ultimate Universe\. 9 unread issues stopped/)).toBeInTheDocument()
  })
})

describe('StopReadingAction on the shared issue card', () => {
  it('exposes Stop reading for the exact series on owned cards only', () => {
    const card = {
      issue_id: 75, thread_id: 8, thread_title: 'Cable', issue_number: 'Annual 1',
      status: 'unread' as const, rating: null, mapping_state: 'unmapped', has_confirmed_identity: false,
    }
    const first = renderWithClient(
      <ComicIssueCard issueId={75} card={card} threadTitle="Cable" issueNumber="Annual 1" status="unread" showMapping={false} />,
    )
    expect(screen.getByRole('button', { name: 'Stop reading Cable' })).toBeInTheDocument()
    first.unmount()
    renderWithClient(
      <ComicIssueCard issueId={75} card={card} threadTitle="Cable" issueNumber="Annual 1" status="unread" showMapping={false} isOwned={false} />,
    )
    expect(screen.queryByRole('button', { name: 'Stop reading Cable' })).not.toBeInTheDocument()
  })
})
