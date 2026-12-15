import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import AbandonmentDialog from '../components/AbandonmentDialog'

const mocks = vi.hoisted(() => ({
  previewAbandonment: vi.fn(),
  commitAbandonment: vi.fn(),
  invalidateAfterAbandonment: vi.fn(),
}))

vi.mock('../services/api-custom-cbl', () => ({
  customCBLApi: {
    previewAbandonment: mocks.previewAbandonment,
    commitAbandonment: mocks.commitAbandonment,
  },
}))

vi.mock('../query/cacheEffects', () => ({
  invalidateAfterAbandonment: (...args: unknown[]) => mocks.invalidateAfterAbandonment(...args),
}))

const entries = [
  { issue_id: 101, thread_id: 1, series_name: 'Ultimate X-Men', issue_number: '13', status: 'unread' as const, skipped: false, gate: 'none' as const },
  { issue_id: 102, thread_id: 2, series_name: 'Ultimate Spider-Man', issue_number: '21', status: 'unread' as const, skipped: false, gate: 'none' as const },
  { issue_id: 103, thread_id: 3, series_name: 'Ultimates', issue_number: '18', status: 'read' as const, skipped: false, gate: 'none' as const },
]

function renderDialog(overrides: Partial<Parameters<typeof AbandonmentDialog>[0]> = {}) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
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
  }
}

beforeEach(() => {
  vi.clearAllMocks()
  mocks.previewAbandonment.mockResolvedValue({
    list_id: 9,
    list_name: 'The Authority',
    mode: 'whole_list',
    anchor_issue_id: null,
    scope_hash: 'hash',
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
  mocks.commitAbandonment.mockResolvedValue({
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
  mocks.invalidateAfterAbandonment.mockResolvedValue(undefined)
})

describe('AbandonmentDialog', () => {
  it('previews the whole list and shows the affected scope', async () => {
    renderDialog({ mode: 'whole_list' })

    await waitFor(() => expect(mocks.previewAbandonment).toHaveBeenCalledWith(9, { mode: 'whole_list' }))
    expect(screen.getByRole('dialog', { name: 'Abandon remaining list' })).toBeInTheDocument()
    expect(screen.getByText(/2 series/)).toBeInTheDocument()
    expect(screen.getByText(/12 unread issues/)).toBeInTheDocument()
    expect(screen.getByText(/Other List/)).toBeInTheDocument()
  })

  it('commits the whole list once and invalidates caches', async () => {
    const user = userEvent.setup()
    const { props } = renderDialog({ mode: 'whole_list' })

    await waitFor(() => expect(mocks.previewAbandonment).toHaveBeenCalled())
    await user.click(screen.getByRole('button', { name: 'Abandon' }))

    await waitFor(() =>
      expect(mocks.commitAbandonment).toHaveBeenCalledWith(9, {
        mode: 'whole_list',
        expected_scope_hash: 'hash',
      }),
    )
    await waitFor(() => expect(props.onAbandoned).toHaveBeenCalledTimes(1))
    expect(mocks.commitAbandonment).toHaveBeenCalledTimes(1)
    expect(mocks.invalidateAfterAbandonment).toHaveBeenCalledWith(expect.anything(), 9)
  })

  it('lets the reader pick an anchor for a downstream branch', async () => {
    const user = userEvent.setup()
    renderDialog({ mode: 'branch' })

    expect(screen.getByRole('dialog', { name: 'Abandon downstream branch' })).toBeInTheDocument()
    expect(await screen.findByText(/Select where abandonment starts/)).toBeInTheDocument()
    await user.click(screen.getByLabelText(/Ultimate X-Men #13/))

    await waitFor(() =>
      expect(mocks.previewAbandonment).toHaveBeenCalledWith(9, {
        mode: 'branch',
        anchor_issue_id: 101,
      }),
    )
  })

  it('cancels without committing', async () => {
    const user = userEvent.setup()
    const { props } = renderDialog({ mode: 'whole_list' })

    await user.click(screen.getByRole('button', { name: 'Cancel' }))

    expect(mocks.commitAbandonment).not.toHaveBeenCalled()
    expect(screen.queryByRole('dialog', { name: 'Abandon remaining list' })).not.toBeInTheDocument()
    expect(props.onClose).toHaveBeenCalledTimes(1)
  })
})
