import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createRef } from 'react'
import { IssueToggleList } from '../pages/QueuePage/IssueToggleList'
import type {
  IssueToggleListApi,
  IssueToggleListDependenciesApi,
  IssueToggleListHandle,
} from '../pages/QueuePage/IssueToggleList'
import type { IssueEditPreviewResponse } from '../services/api-issues'
import type { Issue, IssueListResponse } from '../types'

/**
 * #6596: accepting an alias for every requested number is a source-preserving
 * no-op. The accepted issue keeps its identity mapping in the series that
 * already holds it, so it never appears in this thread and cannot be removed
 * from Edit Series. The dialog must stop promising reuse it cannot show, and
 * no phantom "+1 (pending)" create may be queued for it.
 */
const mockedIssuesApi = {
  list: vi.fn<IssueToggleListApi['list']>(),
  create: vi.fn<IssueToggleListApi['create']>(),
  previewCreate: vi.fn<IssueToggleListApi['previewCreate']>(),
  markRead: vi.fn<IssueToggleListApi['markRead']>(),
  markUnread: vi.fn<IssueToggleListApi['markUnread']>(),
  delete: vi.fn<IssueToggleListApi['delete']>(),
  reorder: vi.fn<IssueToggleListApi['reorder']>(),
}
const mockedDependenciesApi = {
  listForThread: vi.fn<IssueToggleListDependenciesApi['listForThread']>(),
}
const mockedUndo = vi.fn<
  (sessionId: string | number, snapshotId: string | number) => Promise<void>
>()

const ISSUES: Issue[] = [
  {
    id: 1,
    thread_id: 99,
    issue_number: '21',
    status: 'unread',
    read_at: null,
    created_at: '2026-03-08T00:00:00Z',
  },
  {
    id: 2,
    thread_id: 99,
    issue_number: '45',
    status: 'unread',
    read_at: null,
    created_at: '2026-03-08T00:00:00Z',
  },
]

function listResponse(): IssueListResponse {
  return {
    issues: ISSUES,
    total_count: ISSUES.length,
    page_size: 100,
    next_page_token: null,
  }
}

/** Preview where every requested number is an accepted alias: nothing is added. */
function aliasOnlyPreview(): IssueEditPreviewResponse {
  return {
    thread_id: 99,
    thread_title: 'X-Men Unlimited',
    requested_strategy: 'safe_default',
    expected_issue_ids: [1, 2],
    alias_offers: [{
      requested_issue_number: '1',
      existing_issue_id: 55,
      existing_issue_number: '1',
      series_title: 'X-Men Unlimited (Vol. 1) (1993 - 2003)',
      evidence: 'confirmed external identity mapping',
    }],
    default_outcome: {
      strategy: 'safe_default',
      can_commit: true,
      preserves_existing_relative_order: true,
      before: ISSUES.map((issue, index) => ({
        issue_id: issue.id,
        issue_number: issue.issue_number,
        position: index + 1,
        is_new: false,
      })),
      after: ISSUES.map((issue, index) => ({
        issue_id: issue.id,
        issue_number: issue.issue_number,
        position: index + 1,
        is_new: false,
      })),
      added_issue_numbers: [],
      graph: { status: 'ok', cycles: [] },
      conflict_message: null,
    },
    numeric_resort_outcome: null,
  }
}

/** Preview where one number is an accepted alias and one is genuinely new. */
function mixedPreview(): IssueEditPreviewResponse {
  const response = aliasOnlyPreview()
  response.alias_offers = [{
    requested_issue_number: '1',
    existing_issue_id: 55,
    existing_issue_number: '1',
    series_title: 'X-Men Unlimited (Vol. 1) (1993 - 2003)',
    evidence: 'confirmed external identity mapping',
  }]
  response.default_outcome = {
    ...response.default_outcome,
    added_issue_numbers: ['2'],
    after: [
      ...ISSUES.map((issue, index) => ({
        issue_id: issue.id,
        issue_number: issue.issue_number,
        position: index + 1,
        is_new: false,
      })),
      { issue_id: null, issue_number: '2', position: 3, is_new: true },
    ],
  }
  return response
}

async function renderDeferred() {
  const ref = createRef<IssueToggleListHandle>()
  render(
    <IssueToggleList
      ref={ref}
      threadId={99}
      deferred
      issuesApi={mockedIssuesApi}
      dependenciesApi={mockedDependenciesApi}
      undoApi={{ undo: mockedUndo }}
    />,
  )
  await waitFor(() => {
    expect(screen.getAllByTestId(/issue-pill-/).length).toBeGreaterThan(0)
  })
  return ref
}

async function openPreview(range: string) {
  fireEvent.change(screen.getByTestId('issue-add-input'), { target: { value: range } })
  fireEvent.click(screen.getByTestId('issue-add-button'))
  await waitFor(() => {
    expect(screen.getByTestId('edit-series-preview-modal')).toBeInTheDocument()
  })
}

beforeEach(() => {
  vi.clearAllMocks()
  mockedIssuesApi.list.mockResolvedValue(listResponse())
  mockedIssuesApi.create.mockResolvedValue(listResponse())
  mockedIssuesApi.markRead.mockResolvedValue()
  mockedIssuesApi.markUnread.mockResolvedValue()
  mockedIssuesApi.delete.mockResolvedValue()
  mockedIssuesApi.reorder.mockResolvedValue()
  mockedDependenciesApi.listForThread.mockResolvedValue({ thread_id: 99, issues: [] })
  mockedUndo.mockResolvedValue(undefined)
})

describe('IssueToggleList #6596 accepted-alias no-op', () => {
  it('promises no reuse it cannot show and marks the accepted offer as skipped', async () => {
    mockedIssuesApi.previewCreate.mockResolvedValue(aliasOnlyPreview())
    await renderDeferred()
    await openPreview('1')

    expect(screen.getByTestId('preview-alias-offers')).toBeInTheDocument()
    expect(screen.getByTestId('preview-alias-offers')).toHaveTextContent(
      'not added to this one',
    )
    expect(screen.queryByText(/reuse the source issue/)).not.toBeInTheDocument()
    expect(screen.getByTestId('confirm-preview-add')).toBeDisabled()

    fireEvent.click(screen.getByTestId('accept-alias'))
    await waitFor(() => {
      expect(screen.getByTestId('confirm-preview-add')).not.toBeDisabled()
    })

    expect(screen.getByTestId('alias-offer-skipped')).toHaveTextContent(
      'not added to this series; it stays in X-Men Unlimited (Vol. 1) (1993 - 2003)',
    )
    expect(screen.getByTestId('preview-adds-nothing')).toHaveTextContent(
      'Nothing will be added to X-Men Unlimited (#1 skipped)',
    )
    expect(screen.getByTestId('confirm-preview-add')).toHaveTextContent(
      'Skip accepted aliases',
    )
  })

  it('queues no create and shows where the accepted alias stays', async () => {
    mockedIssuesApi.previewCreate.mockResolvedValue(aliasOnlyPreview())
    const ref = await renderDeferred()
    await openPreview('1')

    fireEvent.click(screen.getByTestId('accept-alias'))
    await waitFor(() => {
      expect(screen.getByTestId('confirm-preview-add')).not.toBeDisabled()
    })
    fireEvent.click(screen.getByTestId('confirm-preview-add'))
    await ref.current!.flush()

    expect(mockedIssuesApi.create).not.toHaveBeenCalled()
    expect(screen.queryByTestId('edit-series-preview-modal')).not.toBeInTheDocument()
    expect(screen.queryByTestId('pending-creates')).not.toBeInTheDocument()
    expect(ref.current!.hasPendingMutations()).toBe(false)

    const notice = screen.getByTestId('alias-skip-notice')
    expect(notice).toHaveTextContent('Nothing was added to this series.')
    expect(notice).toHaveTextContent(
      '#1 stays in X-Men Unlimited (Vol. 1) (1993 - 2003) #1',
    )
    expect(notice).toHaveTextContent('there is nothing to save or remove here')
    // The series list itself is unchanged: no hidden or phantom issue.
    expect(screen.getAllByTestId(/issue-pill-/)).toHaveLength(2)
    expect(screen.queryByTestId('issue-add-error')).not.toBeInTheDocument()
  })

  it('still queues the create when part of the range is genuinely new', async () => {
    mockedIssuesApi.previewCreate.mockResolvedValue(mixedPreview())
    const ref = await renderDeferred()
    await openPreview('1-2')

    fireEvent.click(screen.getByTestId('accept-alias'))
    await waitFor(() => {
      expect(screen.getByTestId('confirm-preview-add')).not.toBeDisabled()
    })
    expect(screen.queryByTestId('preview-adds-nothing')).not.toBeInTheDocument()
    fireEvent.click(screen.getByTestId('confirm-preview-add'))
    await ref.current!.flush()

    expect(mockedIssuesApi.create).toHaveBeenCalledWith(
      99,
      '1-2',
      expect.objectContaining({ accepted_alias_numbers: ['1'] }),
    )
    expect(screen.queryByTestId('alias-skip-notice')).not.toBeInTheDocument()
  })
})