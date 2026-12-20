import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import AbandonmentDialog from '../components/AbandonmentDialog'
import { queryKeys } from '../query/queryKeys'
import { customCBLApi } from '../services/api-custom-cbl'

const entries = [
  // SAFETY: Type assertion is safe for test data
  { id: 11, position: 1, issue_id: 101, thread_id: 1, series_name: 'Ultimate X-Men', issue_number: '13', status: 'unread', skipped: false, gate: 'none' as const, checkpoint_target_issue_ids: [] as number[] },
  // SAFETY: Type assertion is safe for test data
  { id: 12, position: 2, issue_id: 102, thread_id: 2, series_name: 'Ultimate Spider-Man', issue_number: '21', status: 'unread', skipped: false, gate: 'none' as const, checkpoint_target_issue_ids: [] as number[] },
  // SAFETY: Type assertion is safe for test data
  { id: 13, position: 3, issue_id: 103, thread_id: 3, series_name: 'Ultimates', issue_number: '18', status: 'read', skipped: false, gate: 'none' as const, checkpoint_target_issue_ids: [] as number[] },
]

function renderDialog(overrides: Partial<Parameters<typeof AbandonmentDialog>[0]> = {}) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  client.setQueryData(queryKeys.customCBLs.detail(9), { id: 9, name: 'The Authority' })
  const props = {
    isOpen: true,
    listId: 9,
    listName: 'The Authority',
    mode: 'whole_list' as const,
    entries,
    onClose: vi.fn(),
    onAbandoned: vi.fn(),
    ...overrides,
  }
  return {
    ...render(
      <QueryClientProvider client={client}>
        <AbandonmentDialog {...props} />
      </QueryClientProvider>,
    ),
    props,
    client,
  }
}

let previewAbandonment: ReturnType<typeof vi.spyOn>
let commitAbandonment: ReturnType<typeof vi.spyOn>

beforeEach(() => {
  previewAbandonment = vi.spyOn(customCBLApi, 'previewAbandonment').mockResolvedValue({
    list_id: 9,
    list_name: 'The Authority',
    mode: 'whole_list',
    anchor_issue_id: null,
    scope_hash: 'hash',
    discards_unstarted_adoption: false,
    affected_series_count: 2,
    unread_issue_count: 12,
    whole_series_count: 2,
    issue_scoped_count: 0,
    protected_series_count: 0,
    protected_issue_count: 0,
    reachable_issue_count: 0,
    reachable_issue_ids: [],
    affected_personal_lists: [
      { id: 9, name: 'The Authority', is_source: true, shared_issue_count: 12 },
      { id: 8, name: 'Other List', is_source: false, shared_issue_count: 4 },
    ],
    shared_commitments: [],
    series: [],
  })
  commitAbandonment = vi.spyOn(customCBLApi, 'commitAbandonment').mockResolvedValue({
    id: 1,
    list_id: 9,
    mode: 'whole_list',
    anchor_issue_id: null,
    status: 'committed',
    scope_hash: 'hash',
    queue_exclusion_group_id: 11,
    created_at: '2026-12-15T00:00:00Z',
    restored_at: null,
    idempotent: false,
    excluded_thread_ids: [1, 2],
    excluded_issue_ids: [101, 102],
    skipped_entry_ids: [],
  })
})

afterEach(() => {
  vi.restoreAllMocks()
})

describe('AbandonmentDialog', () => {
  it('previews the whole list and shows the affected scope', async () => {
    renderDialog({ mode: 'whole_list' })

    await waitFor(() => expect(previewAbandonment).toHaveBeenCalledWith(9, { mode: 'whole_list' }))
    expect(screen.getByRole('dialog', { name: 'Abandon remaining list' })).toBeInTheDocument()
    expect(screen.getByText(/2 series/)).toBeInTheDocument()
    expect(screen.getByText(/12 unread issues/)).toBeInTheDocument()
    expect(screen.getByText(/Other List/)).toBeInTheDocument()
  })

  it('commits the whole list once and invalidates caches', async () => {
    const user = userEvent.setup()
    const { props, client } = renderDialog({ mode: 'whole_list' })
    const following = queryKeys.customCBLs.list()
    const searchResults = queryKeys.search.readingLists('authority')
    const lists = [{ id: 9, name: 'The Authority' }]
    client.setQueryData(following, lists)
    client.setQueryData(searchResults, lists)

    await waitFor(() => expect(previewAbandonment).toHaveBeenCalled())
    await user.click(screen.getByRole('button', { name: 'Abandon' }))

    await waitFor(() =>
      expect(commitAbandonment).toHaveBeenCalledWith(9, {
        mode: 'whole_list',
        expected_scope_hash: 'hash',
      }),
    )
    await waitFor(() => expect(props.onAbandoned).toHaveBeenCalledTimes(1))
    // Success leaves the confirmation: a durable, idempotent commit must not
    // expose an enabled second submit for the same operation.
    await waitFor(() => expect(props.onClose).toHaveBeenCalledTimes(1))
    expect(commitAbandonment).toHaveBeenCalledTimes(1)
    expect(client.getQueryState(queryKeys.customCBLs.detail(9))?.isInvalidated).toBe(true)
    expect(client.getQueryState(following)?.isInvalidated).toBe(true)
    expect(client.getQueryState(searchResults)?.isInvalidated).toBe(true)
  })

  it('stays open with the error so a failed commit can be retried', async () => {
    commitAbandonment.mockRejectedValueOnce(new Error('commit failed'))
    const user = userEvent.setup()
    const { props } = renderDialog({ mode: 'whole_list' })

    await waitFor(() => expect(previewAbandonment).toHaveBeenCalled())
    await user.click(screen.getByRole('button', { name: 'Abandon' }))

    await waitFor(() => expect(screen.getByRole('alert')).toHaveTextContent('commit failed'))
    expect(props.onClose).not.toHaveBeenCalled()
    expect(screen.getByRole('dialog', { name: 'Abandon remaining list' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Abandon' })).toBeEnabled()
    expect(commitAbandonment).toHaveBeenCalledTimes(1)
  })

  it('lets the reader pick an anchor for a downstream branch', async () => {
    const user = userEvent.setup()
    renderDialog({ mode: 'branch' })

    expect(screen.getByRole('dialog', { name: 'Abandon downstream branch' })).toBeInTheDocument()
    expect(await screen.findByText(/Select where abandonment starts/)).toBeInTheDocument()
    await user.click(screen.getByRole('radio', { name: /Ultimate X-Men #13/ }))

    await waitFor(() =>
      expect(previewAbandonment).toHaveBeenCalledWith(9, {
        mode: 'branch',
        anchor_issue_id: 101,
      }),
    )
  })

  it('cancels without committing', async () => {
    const { props } = renderDialog({ mode: 'whole_list' })
    const user = userEvent.setup()

    await user.click(screen.getByRole('button', { name: 'Cancel' }))

    expect(commitAbandonment).not.toHaveBeenCalled()
    expect(props.onClose).toHaveBeenCalledTimes(1)
  })

  it('shows discard action for an unstarted adoption and reports discard', async () => {
    previewAbandonment.mockResolvedValueOnce({
      list_id: 9,
      list_name: 'The Authority',
      mode: 'whole_list',
      anchor_issue_id: null,
      scope_hash: 'discard-hash',
      discards_unstarted_adoption: true,
      affected_series_count: 2,
      unread_issue_count: 12,
      whole_series_count: 2,
      issue_scoped_count: 0,
      protected_series_count: 0,
      protected_issue_count: 0,
      reachable_issue_count: 0,
      reachable_issue_ids: [],
      affected_personal_lists: [
        { id: 9, name: 'The Authority', is_source: true, shared_issue_count: 12 },
      ],
      shared_commitments: [],
      series: [],
    })
    commitAbandonment.mockResolvedValueOnce(null)
    const user = userEvent.setup()
    const { props } = renderDialog({ mode: 'whole_list' })

    await waitFor(() => expect(previewAbandonment).toHaveBeenCalled())
    expect(screen.getByRole('dialog', { name: 'Remove unstarted list' })).toBeInTheDocument()
    expect(screen.getByText(/has not been started/i)).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Remove' }))

    await waitFor(() =>
      expect(commitAbandonment).toHaveBeenCalledWith(9, {
        mode: 'whole_list',
        expected_scope_hash: 'discard-hash',
      }),
    )
    await waitFor(() => expect(props.onAbandoned).toHaveBeenCalledWith(true))
  })
})
