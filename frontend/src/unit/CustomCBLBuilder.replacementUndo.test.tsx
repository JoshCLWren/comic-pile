import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import { queryKeys } from '../query/queryKeys'
import { issueCardsApi } from '../services/issueCardsApi'
import { existingList } from './fixtures/customCblFixture'

const mocks = vi.hoisted(() => ({
  list: vi.fn(),
  get: vi.fn(),
  create: vi.fn(),
  update: vi.fn(),
  delete: vi.fn(),
  searchIssues: vi.fn(),
  replacementPreview: vi.fn(),
  replacementCommit: vi.fn(),
  replacementUndoSnapshot: vi.fn(),
  replacementUndo: vi.fn(),
}))
vi.mock('../services/api-custom-cbl', async () => {
  const actual = await vi.importActual<typeof import('../services/api-custom-cbl')>(
    '../services/api-custom-cbl',
  )
  return { ...actual, customCBLApi: mocks }
})
const cblMocks = vi.hoisted(() => ({ discover: vi.fn(), preview: vi.fn() }))
vi.mock('../services/api-cbl-sources', async () => {
  const actual = await vi.importActual<typeof import('../services/api-cbl-sources')>(
    '../services/api-cbl-sources',
  )
  return { ...actual, cblSourcesApi: cblMocks }
})

const snapshot = {
  listId: 9,
  snapshotId: 12,
  expectedUpdatedAt: '2026-09-14T03:00:00Z',
  sourceLabel: 'Global Starman CBL',
}

function renderEditor(client: QueryClient, initialListId = 9) {
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <CustomCBLBuilder planId={18} initialListId={initialListId} />
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

function makeClient() {
  return new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
}

describe('CustomCBLBuilder replacement undo', () => {
  beforeEach(() => {
    vi.resetAllMocks()
    vi.spyOn(issueCardsApi, 'fetchCards').mockResolvedValue([])
    mocks.list.mockResolvedValue([
      { id: 9, name: existingList.name, description: existingList.description,
        mode: existingList.mode, issue_count: 2, updated_at: existingList.updated_at },
      { id: 10, name: existingList.name, description: null,
        mode: existingList.mode, issue_count: 1, updated_at: '2026-09-14T04:00:00Z' },
    ])
    mocks.get.mockResolvedValue(existingList)
    mocks.searchIssues.mockResolvedValue([])
    mocks.replacementUndoSnapshot.mockResolvedValue(snapshot)
    mocks.replacementUndo.mockResolvedValue({
      target_list_id: 9,
      snapshot_id: 12,
      updated_at: '2026-09-14T03:10:00Z',
      restored_issue_ids: [26360, 30001],
      replayed: false,
    })
    mocks.update.mockResolvedValue(existingList)
    mocks.delete.mockResolvedValue(undefined)
  })

  it('restores Undo from server state on empty cache and sends the snapshot token', async () => {
    const client = makeClient()
    renderEditor(client)

    expect(await screen.findByRole('button', { name: 'Undo last save' })).toBeInTheDocument()
    expect(mocks.replacementUndoSnapshot).toHaveBeenCalledWith(9)

    fireEvent.click(screen.getByRole('button', { name: 'Undo last save' }))

    await waitFor(() => expect(mocks.replacementUndo).toHaveBeenCalledTimes(1))
    expect(mocks.replacementUndo).toHaveBeenCalledWith(9, {
      snapshot_id: 12,
      expected_updated_at: '2026-09-14T03:00:00Z',
      idempotency_key: 'undo-9-12-2026-09-14T03:00:00Z',
    })
    expect(mocks.get).toHaveBeenCalledWith(9)
  })

  it('restores the affordance after remount from server state', async () => {
    const client = makeClient()
    const view = renderEditor(client)
    expect(await screen.findByRole('button', { name: 'Undo last save' })).toBeInTheDocument()

    view.unmount()
    mocks.replacementUndoSnapshot.mockClear()

    renderEditor(client)
    expect(await screen.findByRole('button', { name: 'Undo last save' })).toBeInTheDocument()
    expect(mocks.replacementUndoSnapshot).toHaveBeenCalledWith(9)
  })

  it('clears the affordance after a successful Undo', async () => {
    const client = makeClient()
    renderEditor(client)
    mocks.replacementUndoSnapshot.mockResolvedValue(null)
    fireEvent.click(await screen.findByRole('button', { name: 'Undo last save' }))

    await waitFor(() => expect(mocks.replacementUndo).toHaveBeenCalledTimes(1))
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Undo last save' })).not.toBeInTheDocument())
    expect(client.getQueryData(queryKeys.customCBLs.replacementUndo(9))).toBeNull()
  })

  it('clears the affordance when a newer save succeeds', async () => {
    const client = makeClient()
    renderEditor(client)
    expect(await screen.findByRole('button', { name: 'Undo last save' })).toBeInTheDocument()

    mocks.replacementUndoSnapshot.mockResolvedValue(null)
    fireEvent.click(screen.getByLabelText(/Strict/))
    fireEvent.click(screen.getByRole('button', { name: 'Save custom CBL' }))

    await waitFor(() => expect(mocks.update).toHaveBeenCalledTimes(1))
    // debug
    console.log('qdata=', JSON.stringify(client.getQueryData(queryKeys.customCBLs.replacementUndo(9))))
    console.log('all=', JSON.stringify(client.getQueryCache().getAll().filter(q=>String(q.queryKey).includes('replacementUndo')).map(q=>({k:q.queryKey,d:q.state.data,st:q.state.status,fu:q.state.fetchStatus,ua:q.state.dataUpdatedAt}))))
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Undo last save' })).not.toBeInTheDocument())
    expect(client.getQueryData(queryKeys.customCBLs.replacementUndo(9))).toBeNull()
  })

  it('clears the affordance when the list is deleted', async () => {
    const client = makeClient()
    renderEditor(client)
    expect(await screen.findByRole('button', { name: 'Undo last save' })).toBeInTheDocument()

    mocks.replacementUndoSnapshot.mockResolvedValue(null)
    fireEvent.click(screen.getByRole('button', { name: 'Delete' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Delete custom CBL' }))

    await waitFor(() => expect(mocks.delete).toHaveBeenCalledWith(9))
    expect(client.getQueryData(queryKeys.customCBLs.replacementUndo(9))).toBeNull()
  })

  it('clears a stale token and shows the stale message', async () => {
    mocks.replacementUndo.mockRejectedValueOnce({
      isAxiosError: true,
      response: { status: 409, data: { detail: { code: 'replacement_undo_stale', message: 'stale' } } },
    })
    const client = makeClient()
    renderEditor(client)
    fireEvent.click(await screen.findByRole('button', { name: 'Undo last save' }))

    mocks.replacementUndoSnapshot.mockResolvedValue(null)
    expect(await screen.findByRole('alert')).toHaveTextContent('Undo is no longer available.')
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Undo last save' })).not.toBeInTheDocument())
    expect(client.getQueryData(queryKeys.customCBLs.replacementUndo(9))).toBeNull()
  })

  it('never adopts a same-named other list token', async () => {
    const client = makeClient()
    // Seed a token for list 9 (same name as list 10) and make the server report
    // no reversible snapshot for list 10.
    client.setQueryData(queryKeys.customCBLs.replacementUndo(9), snapshot)
    mocks.replacementUndoSnapshot.mockImplementation(async (listId: number) =>
      listId === 9 ? snapshot : null,
    )
    mocks.get.mockResolvedValue({ ...existingList, id: 10, name: existingList.name })

    renderEditor(client, 10)

    await screen.findByText('Starman #55')
    await waitFor(() => expect(mocks.replacementUndoSnapshot).toHaveBeenCalledWith(10))
    expect(screen.queryByRole('button', { name: 'Undo last save' })).not.toBeInTheDocument()
  })
})
