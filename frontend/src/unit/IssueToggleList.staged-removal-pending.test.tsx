import { fireEvent, render, screen } from '../test/renderWithQueryClient'
import { createRef } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { IssueToggleList } from '../pages/QueuePage/IssueToggleList'
import type {
  IssueToggleListApi,
  IssueToggleListDependenciesApi,
  IssueToggleListHandle,
} from '../pages/QueuePage/IssueToggleList.api'
import type { IssueEditPreviewResponse } from '../services/api-issues'
import type { Issue, IssueListResponse } from '../types'

/**
 * Regression coverage for #5864 / MQA-QUEUE-008: a staged structural edit must
 * mark the Edit Series draft dirty immediately. Since #4654 the mutation is
 * enqueued only after a structure-preview confirmation, so the parent's
 * queued-mutation signal alone leaves a window where closing silently discards
 * an edit the reader believes is staged. Issue removal was retired in #6742,
 * so a reorder is the structural edit left to cover.
 */

const mockedIssuesApi = {
  list: vi.fn<IssueToggleListApi['list']>(),
  create: vi.fn<IssueToggleListApi['create']>(),
  previewCreate: vi.fn<IssueToggleListApi['previewCreate']>(),
  previewReorder: vi.fn<NonNullable<IssueToggleListApi['previewReorder']>>(),
  markRead: vi.fn<IssueToggleListApi['markRead']>(),
  markUnread: vi.fn<IssueToggleListApi['markUnread']>(),
  reorder: vi.fn<IssueToggleListApi['reorder']>(),
}
const mockedDependenciesApi = {
  listForThread: vi.fn<IssueToggleListDependenciesApi['listForThread']>(),
}

const ISSUES: Issue[] = [
  { id: 1, thread_id: 99, issue_number: '3', status: 'read', read_at: 'now', created_at: 'now' },
  { id: 2, thread_id: 99, issue_number: '4', status: 'unread', read_at: null, created_at: 'now' },
]
const listResponse: IssueListResponse = {
  issues: ISSUES, total_count: ISSUES.length, page_size: 100, next_page_token: null,
}
async function renderList(onPendingMutationsChange: (pending: boolean) => void) {
  const ref = createRef<IssueToggleListHandle>()
  render(
    <IssueToggleList
      ref={ref}
      threadId={99}
      deferred
      issuesApi={mockedIssuesApi}
      dependenciesApi={mockedDependenciesApi}
      onPendingMutationsChange={onPendingMutationsChange}
    />,
  )
  await screen.findByTestId('issue-pill-2')
  return ref
}

beforeEach(() => {
  vi.clearAllMocks()
  mockedIssuesApi.list.mockResolvedValue(listResponse)
  mockedDependenciesApi.listForThread.mockResolvedValue({ thread_id: 99, issues: [] })
})

describe('IssueToggleList staged edit dirtiness (#5864)', () => {
  it('marks the draft dirty as soon as a reorder is staged, before preview confirmation', async () => {
    mockedIssuesApi.previewReorder.mockImplementation(
      () => new Promise<IssueEditPreviewResponse>(() => undefined),
    )
    const onPending = vi.fn()
    const ref = await renderList(onPending)

    fireEvent.click(screen.getByTestId('issue-move-down-1'))
    expect(screen.getByTestId('pending-reorder-preview')).toBeInTheDocument()
    expect(onPending).toHaveBeenLastCalledWith(true)
    expect(ref.current?.hasPendingMutations()).toBe(false)
    expect(mockedIssuesApi.reorder).not.toHaveBeenCalled()
  })
})
