import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import type { AxiosAdapter } from 'axios'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import DuplicateReconciliationPage from '../pages/DuplicateReconciliationPage'
import { issueDuplicateReconciliationApi } from '../services/api-issue-duplicate-reconciliation'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import api from '../services/api'
import {
  installNetworkLedger,
  type LedgerResponse,
  type NetworkLedger,
} from '../test/network-budget/requestLedger'
import type {
  DuplicateCandidateGroup,
  DuplicateDetectionResponse,
  DuplicateIssueEvidence,
  ReconcileApplyResponse,
  ReconcilePreviewResponse,
  ReconcileUndoResponse,
} from '../types'

const DETECT = 'GET /api/v2/issue-duplicate-reconciliation/detect'
const PREVIEW = 'POST /api/v2/issue-duplicate-reconciliation/preview'
const APPLY = 'POST /api/v2/issue-duplicate-reconciliation/apply'
const UNDO = 'POST /api/v2/issue-duplicate-reconciliation/undo'
const WRITE_BY_URL = new Map([
  ['/v2/issue-duplicate-reconciliation/preview', PREVIEW],
  ['/v2/issue-duplicate-reconciliation/apply', APPLY],
  ['/v2/issue-duplicate-reconciliation/undo', UNDO],
])

/**
 * The real reconciliation client runs against a network ledger. Each route
 * answers from a queue of one-shot replies, then from its standing reply.
 */
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let standing: Map<string, LedgerResponse>
let queued: Map<string, LedgerResponse[]>
let writes: Array<{ route: string; body: unknown }>

function reply(route: string): LedgerResponse {
  return queued.get(route)?.shift() ?? standing.get(route) ?? { status: 500, data: {} }
}

function serve(route: string, response: LedgerResponse) {
  standing.set(route, response)
}

function serveOnce(route: string, response: LedgerResponse) {
  queued.set(route, [...(queued.get(route) ?? []), response])
}

function bodiesSent(route: string): unknown[] {
  return writes.filter((write) => write.route === route).map((write) => write.body)
}

function detectCalls(): number {
  return ledger.requests().filter((request) => `${request.method} ${request.path}` === DETECT).length
}

function evidence(overrides: Partial<DuplicateIssueEvidence> = {}): DuplicateIssueEvidence {
  return {
    issue_id: 10,
    thread_id: 100,
    thread_title: 'Mister Miracle',
    issue_number: '1',
    status: 'read',
    read_at: '2026-01-02T00:00:00Z',
    created_at: '2026-01-01T00:00:00Z',
    merged_into_issue_id: null,
    comicvine_issue_id: '4001',
    comicvine_volume_id: 900,
    comicvine_issue_number: '1',
    comicvine_story_number: null,
    rating_events: [{ event_id: 5, rating: 5, timestamp: '2026-01-02T00:00:00Z' }],
    read_events: [
      { event_id: 6, timestamp: '2026-01-02T00:00:00Z', issue_number: '1', is_synthetic: false },
    ],
    list_memberships: [{ list_id: 7, list_name: 'Owned', position: 1, entry_id: 8 }],
    is_synthetic_placeholder_read: false,
    ...overrides,
  }
}

function group(overrides: Partial<DuplicateCandidateGroup> = {}): DuplicateCandidateGroup {
  return {
    group_key: 'cv-volume-900:4001',
    confidence: 'high',
    reason: 'Verified provider identity',
    evidence: [evidence(), evidence({ issue_id: 11, issue_number: 'Annual 1' })],
    suggested_canonical_issue_id: 10,
    suggested_duplicate_issue_ids: [11],
    ...overrides,
  }
}

function detections(groups: DuplicateCandidateGroup[]): DuplicateDetectionResponse {
  return { groups }
}

function previewResponse(
  overrides: Partial<ReconcilePreviewResponse> = {},
): ReconcilePreviewResponse {
  return {
    canonical_issue_id: 10,
    duplicate_issue_ids: [11],
    canonical: evidence(),
    duplicates: [evidence({ issue_id: 11 })],
    actions: [
      {
        kind: 'link_provider_mapping',
        description: 'Link the verified provider mapping',
        safe: true,
        requires_decision: false,
        decision_key: null,
      },
      {
        kind: 'move_rating',
        description: 'Move a conflicting genuine rating',
        safe: false,
        requires_decision: true,
        decision_key: 'cross_volume:11',
      },
    ],
    warnings: ['Artificial suppression timestamp excluded'],
    can_apply: true,
    preview_token: 'token-1',
    ...overrides,
  }
}

function applyResponse(overrides: Partial<ReconcileApplyResponse> = {}): ReconcileApplyResponse {
  return {
    canonical_issue_id: 10,
    merged_issue_ids: [11],
    moved_event_ids: [5],
    moved_mapping_ids: [6],
    moved_list_entry_ids: [7],
    suppressed_duplicate_issue_ids: [11],
    undo_snapshot_id: 55,
    warnings: [],
    ...overrides,
  }
}

function undoResponse(overrides: Partial<ReconcileUndoResponse> = {}): ReconcileUndoResponse {
  return { reconciliation_id: 55, undone: true, warnings: [], ...overrides }
}

async function renderWithGroup(candidateGroup = group()) {
  serve(DETECT, { data: detections([candidateGroup]) })
  render(<DuplicateReconciliationPage />)
  await screen.findByText(candidateGroup.reason)
  await userEvent.click(screen.getByText(candidateGroup.reason))
}

beforeEach(() => {
  standing = new Map([
    [DETECT, { data: detections([]) }],
    [PREVIEW, { data: previewResponse() }],
    [APPLY, { data: applyResponse() }],
    [UNDO, { data: undoResponse() }],
  ])
  queued = new Map()
  writes = []
  ledger = installNetworkLedger(api, {
    handlers: {
      [DETECT]: () => reply(DETECT),
      [PREVIEW]: () => reply(PREVIEW),
      [APPLY]: () => reply(APPLY),
      [UNDO]: () => reply(UNDO),
    },
  })
  // SAFETY: installNetworkLedger always installs an axios adapter function.
  const ledgerAdapter = api.defaults.adapter as AxiosAdapter
  api.defaults.adapter = (config) => {
    const route = config.method === 'post' ? WRITE_BY_URL.get(String(config.url)) : undefined
    if (route) writes.push({ route, body: JSON.parse(String(config.data)) })
    return ledgerAdapter(config)
  }
})

afterEach(() => {
  expect(ledger.unhandled().filter((request) => request !== 'GET /api/v2/auth/csrf')).toEqual([])
  api.defaults.adapter = originalAdapter
  vi.restoreAllMocks()
  queryClient.clear()
})

describe('DuplicateReconciliationPage', () => {
  it('shows a loading state while detections are pending', () => {
    // A detection request that never settles keeps the page loading.
    vi.spyOn(issueDuplicateReconciliationApi, 'detect').mockReturnValue(new Promise(() => undefined))

    render(<DuplicateReconciliationPage />)

    expect(screen.getByText('Loading…')).toBeInTheDocument()
  })

  it('reports a detection load failure', async () => {
    serve(DETECT, { status: 503, data: { detail: 'detections unavailable' } })

    render(<DuplicateReconciliationPage />)

    expect(await screen.findByText('Failed to load detections.')).toBeInTheDocument()
  })

  it('shows an empty state when no duplicate group is detected', async () => {
    render(<DuplicateReconciliationPage />)

    expect(await screen.findByText('No duplicate groups detected.')).toBeInTheDocument()
    expect(screen.getByText('Select a detected group to preview reconciliation.')).toBeInTheDocument()
  })

  it('refetches detections when Refresh is clicked', async () => {
    render(<DuplicateReconciliationPage />)
    await screen.findByText('No duplicate groups detected.')

    await userEvent.click(screen.getByRole('button', { name: 'Refresh' }))

    await waitFor(() => expect(detectCalls()).toBe(2))
  })

  it('shows identity, volume, ratings, read events and memberships with labels', async () => {
    await renderWithGroup(
      group({
        evidence: [
          evidence({ is_synthetic_placeholder_read: true, read_at: '2026-01-01T00:00:00Z' }),
          evidence({
            issue_id: 11,
            issue_number: 'Annual 1',
            merged_into_issue_id: 10,
            comicvine_issue_id: null,
          }),
        ],
      }),
    )

    expect(screen.getByText('Mister Miracle #1')).toBeInTheDocument()
    expect(screen.getByText('4001')).toBeInTheDocument()
    expect(screen.getAllByText('900')).toHaveLength(2)
    expect(screen.getAllByText('—').length).toBeGreaterThan(0)
    expect(screen.getAllByText(/^Canonical$/)).toHaveLength(1)
    expect(screen.getAllByText(/^Duplicate$/)).toHaveLength(1)
    expect(screen.queryAllByText(/^Related$/)).toHaveLength(0)
    expect(screen.getByText('Invalid synthetic placeholder read (read_at before created_at)')).toBeInTheDocument()
    expect(screen.getByText('Merged into issue 10')).toBeInTheDocument()
    expect(screen.getAllByText('Ratings:')).toHaveLength(2)
    expect(screen.getAllByText('Read events:')).toHaveLength(2)
    expect(screen.getAllByText('List memberships:')).toHaveLength(2)
  })

  it('lets the reader change the canonical issue and toggle duplicate selection', async () => {
    await renderWithGroup()

    await userEvent.click(screen.getByRole('button', { name: 'Canonical: #Annual 1 (11)' }))
    expect(screen.getByRole('checkbox', { name: 'Duplicate: #1 (10)' })).toBeChecked()
    expect(screen.getByRole('checkbox', { name: 'Duplicate: #Annual 1 (11)' })).toBeDisabled()

    await userEvent.click(screen.getByRole('checkbox', { name: 'Duplicate: #1 (10)' }))
    expect(screen.getByRole('checkbox', { name: 'Duplicate: #1 (10)' })).not.toBeChecked()

    await userEvent.click(screen.getByRole('checkbox', { name: 'Duplicate: #1 (10)' }))
    expect(screen.getByRole('checkbox', { name: 'Duplicate: #1 (10)' })).toBeChecked()
    expect(screen.getByRole('checkbox', { name: 'Duplicate: #Annual 1 (11)' })).toBeDisabled()
  })

  it('previews the canonical, aliases, actions and warnings', async () => {
    await renderWithGroup()

    await userEvent.click(screen.getByRole('button', { name: 'Preview resolution' }))

    expect(await screen.findByText('Artificial suppression timestamp excluded')).toBeInTheDocument()
    expect(screen.getByText('Link the verified provider mapping')).toBeInTheDocument()
    expect(screen.getByText('Move a conflicting genuine rating')).toBeInTheDocument()
    expect(bodiesSent(PREVIEW)).toEqual([
      { canonical_issue_id: 10, duplicate_issue_ids: [11], decisions: {} },
    ])
  })

  it('offers a reversible safe-link versus keep-distinct choice, applies and undoes', async () => {
    await renderWithGroup()
    await userEvent.click(screen.getByRole('button', { name: 'Preview resolution' }))
    await screen.findByText('Move a conflicting genuine rating')

    await userEvent.click(screen.getByRole('button', { name: 'Keep distinct' }))
    await waitFor(() => expect(bodiesSent(PREVIEW)).toHaveLength(2))
    expect(bodiesSent(PREVIEW).at(-1)).toEqual({
      canonical_issue_id: 10,
      duplicate_issue_ids: [11],
      decisions: { 'cross_volume:11': 'keep_distinct' },
    })
    expect(screen.getByRole('button', { name: 'Keep distinct' })).toHaveAttribute(
      'aria-pressed',
      'true',
    )

    await userEvent.click(screen.getByRole('button', { name: 'Safe link (merge)' }))
    await waitFor(() => expect(bodiesSent(PREVIEW)).toHaveLength(3))
    expect(bodiesSent(PREVIEW).at(-1)).toEqual({
      canonical_issue_id: 10,
      duplicate_issue_ids: [11],
      decisions: { 'cross_volume:11': 'merge' },
    })

    await userEvent.click(screen.getByRole('button', { name: 'Apply reconciliation' }))
    expect(await screen.findByText('Reconciled. Undo ID: 55')).toBeInTheDocument()
    expect(bodiesSent(APPLY)).toEqual([
      {
        canonical_issue_id: 10,
        duplicate_issue_ids: [11],
        decisions: { 'cross_volume:11': 'merge' },
        preview_token: 'token-1',
      },
    ])

    await userEvent.click(screen.getByRole('button', { name: 'Undo #55' }))
    expect(await screen.findByText('Undid reconciliation 55')).toBeInTheDocument()
    expect(bodiesSent(UNDO)).toEqual([{ reconciliation_id: 55 }])
  })

  it('keeps Undo available when the applied group disappears from detections', async () => {
    await renderWithGroup()
    await userEvent.click(screen.getByRole('button', { name: 'Preview resolution' }))
    await screen.findByText('Move a conflicting genuine rating')
    serve(DETECT, { data: detections([]) })
    await userEvent.click(screen.getByRole('button', { name: 'Refresh' }))
    await waitFor(() => expect(screen.getByText('No duplicate groups detected.')).toBeInTheDocument())

    await userEvent.click(screen.getByRole('button', { name: 'Apply reconciliation' }))
    expect(await screen.findByRole('button', { name: 'Undo #55' })).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: 'Undo #55' }))
    expect(await screen.findByText('Undid reconciliation 55')).toBeInTheDocument()
  })

  it('explains why Apply is disabled and keeps choices reversible when a preview is not applicable', async () => {
    await renderWithGroup()
    serve(PREVIEW, { data: previewResponse({ can_apply: false }) })

    await userEvent.click(screen.getByRole('button', { name: 'Preview resolution' }))

    expect(await screen.findByRole('button', { name: 'Apply reconciliation' })).toBeDisabled()
    expect(
      screen.getByText(/Apply is disabled until every flagged alias has an explicit/),
    ).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }))
    expect(screen.queryByText('Artificial suppression timestamp excluded')).not.toBeInTheDocument()
  })

  it('surfaces preview, apply and undo failures without losing the decision surface', async () => {
    await renderWithGroup()
    serveOnce(PREVIEW, { status: 500, data: {} })

    await userEvent.click(screen.getByRole('button', { name: 'Preview resolution' }))
    expect(await screen.findByText('Request failed with status code 500')).toBeInTheDocument()

    await userEvent.click(screen.getByRole('button', { name: 'Preview resolution' }))
    await screen.findByText('Move a conflicting genuine rating')
    serveOnce(APPLY, { status: 409, data: {} })

    await userEvent.click(screen.getByRole('button', { name: 'Apply reconciliation' }))
    expect(await screen.findByText('Request failed with status code 409')).toBeInTheDocument()
    expect(screen.getByText('Move a conflicting genuine rating')).toBeInTheDocument()

    serve(APPLY, { data: applyResponse({ undo_snapshot_id: 77 }) })
    await userEvent.click(screen.getByRole('button', { name: 'Apply reconciliation' }))
    expect(await screen.findByRole('button', { name: 'Undo #77' })).toBeInTheDocument()

    serveOnce(UNDO, { status: 503, data: {} })
    await userEvent.click(screen.getByRole('button', { name: 'Undo #77' }))
    expect(await screen.findByText('Request failed with status code 503')).toBeInTheDocument()
  })

  it('handles non-Error rejections and an apply without an undo snapshot', async () => {
    await renderWithGroup()
    // Axios always rejects with an Error, so a non-Error rejection needs a spy.
    vi.spyOn(issueDuplicateReconciliationApi, 'preview').mockRejectedValueOnce('preview offline')

    await userEvent.click(screen.getByRole('button', { name: 'Preview resolution' }))
    expect(await screen.findByText('Preview failed')).toBeInTheDocument()

    serveOnce(APPLY, { data: applyResponse({ undo_snapshot_id: null }) })
    await userEvent.click(screen.getByRole('button', { name: 'Preview resolution' }))
    await screen.findByText('Move a conflicting genuine rating')
    await userEvent.click(screen.getByRole('button', { name: 'Apply reconciliation' }))
    expect(await screen.findByText('Reconciled. Undo ID: n/a')).toBeInTheDocument()
  })

  it('reconciles reader surfaces after apply and undo, but never after failures', async () => {
    await renderWithGroup()
    await userEvent.click(screen.getByRole('button', { name: 'Preview resolution' }))
    await screen.findByText('Move a conflicting genuine rating')
    const invalidate = vi.spyOn(queryClient, 'invalidateQueries').mockResolvedValue()
    const reset = vi.spyOn(queryClient, 'resetQueries').mockResolvedValue()
    try {
      serveOnce(APPLY, { status: 409, data: {} })
      await userEvent.click(screen.getByRole('button', { name: 'Apply reconciliation' }))
      expect(await screen.findByText('Request failed with status code 409')).toBeInTheDocument()
      expect(invalidate).not.toHaveBeenCalled()
      expect(reset).not.toHaveBeenCalled()

      await userEvent.click(screen.getByRole('button', { name: 'Apply reconciliation' }))
      expect(await screen.findByRole('button', { name: 'Undo #55' })).toBeInTheDocument()
      expect(reset).toHaveBeenCalledWith({ queryKey: queryKeys.queue.pages() })
      for (const key of [
        queryKeys.issueDuplicateReconciliation.all,
        queryKeys.readingGraph.all,
        queryKeys.activity.all,
        queryKeys.customCBLs.all,
      ]) {
        expect(invalidate).toHaveBeenCalledWith(
          expect.objectContaining({ queryKey: key }),
        )
      }

      invalidate.mockClear()
      reset.mockClear()
      serveOnce(UNDO, { status: 503, data: {} })
      await userEvent.click(screen.getByRole('button', { name: 'Undo #55' }))
      expect(await screen.findByText('Request failed with status code 503')).toBeInTheDocument()
      expect(invalidate).not.toHaveBeenCalled()
      expect(reset).not.toHaveBeenCalled()

      await userEvent.click(screen.getByRole('button', { name: 'Undo #55' }))
      expect(await screen.findByText('Undid reconciliation 55')).toBeInTheDocument()
      expect(invalidate).toHaveBeenCalledWith({
        queryKey: queryKeys.issueDuplicateReconciliation.all,
      })
    } finally {
      invalidate.mockRestore()
      reset.mockRestore()
    }
  })
})
