import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import { queryKeys } from '../query/queryKeys'
import { issueCardsApi } from '../services/issueCardsApi'
import { existingList } from './fixtures/customCblFixture'
import { installReadingListTransport, jsonBody, listSummary, type ReadingListTransport } from './testUtils/readingListTransport'

let transport: ReadingListTransport

const UNDO = 'POST /api/v2/reading-lists/9/replacements:undo'
const snapshotKey = (listId: number) => `GET /api/v2/reading-lists/${listId}/replacement-snapshots/latest`

const snapshot = {
  listId: 9,
  snapshotId: 12,
  expectedUpdatedAt: '2026-09-14T03:00:00Z',
  sourceLabel: 'Global Starman CBL',
}

/** Serve the latest durable Undo token for one list, or none (404). */
function serveSnapshot(listId: number, available: boolean) {
  transport.handlers[snapshotKey(listId)] = () => available
    ? { data: { snapshot_id: snapshot.snapshotId, expected_updated_at: snapshot.expectedUpdatedAt, source_label: snapshot.sourceLabel } }
    : { status: 404, data: { detail: 'No reversible replacement' } }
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
    transport = installReadingListTransport({
      'GET /api/v2/reading-lists': () => ({ data: [
        listSummary(existingList),
        { id: 10, name: existingList.name, description: null,
          mode: existingList.mode, issue_count: 1, updated_at: '2026-09-14T04:00:00Z' },
      ] }),
      'GET /api/v2/reading-lists/9': () => ({ data: existingList }),
<<<<<<< HEAD
=======
      // The builder reads the saved reader projection for position/eligibility (#6737).
      'GET /api/v2/reading-lists/9/reader': () => ({ data: { entries: existingList.entries.map((entry) => ({ ...entry, availability: entry.status === 'read' ? 'read' : entry.skipped ? 'excluded' : 'available', explanation: null })) } }),
      'GET /api/v2/reading-lists/10/reader': () => ({ data: { entries: existingList.entries.map((entry) => ({ ...entry, availability: entry.status === 'read' ? 'read' : entry.skipped ? 'excluded' : 'available', explanation: null })) } }),
>>>>>>> origin/main
      'GET /api/v2/reading-lists/issue-candidates': () => ({ data: [] }),
      [UNDO]: () => ({ data: {
        target_list_id: 9,
        snapshot_id: 12,
        updated_at: '2026-09-14T03:10:00Z',
        restored_issue_ids: [26360, 30001],
        replayed: false,
      } }),
      'PUT /api/v2/reading-lists/9': () => ({ data: existingList }),
      'DELETE /api/v2/reading-lists/9': () => ({ status: 204 }),
    })
    serveSnapshot(9, true)
  })

  afterEach(() => {
<<<<<<< HEAD
    transport.restore()
=======
    const unhandled = transport.ledger.unhandled()
    transport.restore()
    expect(unhandled).toEqual([])
>>>>>>> origin/main
    vi.restoreAllMocks()
  })

  it('restores Undo from server state on empty cache and sends the snapshot token', async () => {
    const client = makeClient()
    renderEditor(client)

    expect(await screen.findByRole('button', { name: 'Undo last save' })).toBeInTheDocument()
    expect(transport.calls(snapshotKey(9)).length).toBeGreaterThan(0)
    const listReadsBeforeUndo = transport.calls('GET /api/v2/reading-lists/9').length

    fireEvent.click(screen.getByRole('button', { name: 'Undo last save' }))

    await waitFor(() => expect(transport.calls(UNDO)).toHaveLength(1))
    expect(jsonBody(transport.calls(UNDO)[0]!)).toEqual({
      snapshot_id: 12,
      expected_updated_at: '2026-09-14T03:00:00Z',
      idempotency_key: 'undo-9-12-2026-09-14T03:00:00Z',
    })
    // The restored list is read back from the server after the Undo.
    await waitFor(() => expect(transport.calls('GET /api/v2/reading-lists/9').length).toBeGreaterThan(listReadsBeforeUndo))
  })

  it('restores the affordance after remount from server state', async () => {
    const client = makeClient()
    const view = renderEditor(client)
    expect(await screen.findByRole('button', { name: 'Undo last save' })).toBeInTheDocument()

    view.unmount()
    const readsBeforeRemount = transport.calls(snapshotKey(9)).length

    renderEditor(client)
    expect(await screen.findByRole('button', { name: 'Undo last save' })).toBeInTheDocument()
    await waitFor(() => expect(transport.calls(snapshotKey(9)).length).toBeGreaterThan(readsBeforeRemount))
  })

  it('clears the affordance after a successful Undo', async () => {
    const client = makeClient()
    renderEditor(client)
    const undo = await screen.findByRole('button', { name: 'Undo last save' })
    serveSnapshot(9, false)
    fireEvent.click(undo)

    await waitFor(() => expect(transport.calls(UNDO)).toHaveLength(1))
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Undo last save' })).not.toBeInTheDocument())
    expect(client.getQueryData(queryKeys.customCBLs.replacementUndo(9))).toBeNull()
  })

  it('clears the affordance when a newer save succeeds', async () => {
    const client = makeClient()
    const view = renderEditor(client)
    expect(await screen.findByRole('button', { name: 'Undo last save' })).toBeInTheDocument()

    serveSnapshot(9, false)
    fireEvent.click(screen.getByLabelText(/Strict/))
    fireEvent.click(screen.getByRole('button', { name: 'Save changes' }))

    await waitFor(() => expect(transport.calls('PUT /api/v2/reading-lists/9')).toHaveLength(1))
    await waitFor(() => expect(client.getQueryData(queryKeys.customCBLs.replacementUndo(9))).toBeNull())

    view.unmount()
    renderEditor(client)
    await screen.findByText('Starman #55')
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Undo last save' })).not.toBeInTheDocument())
  })

  it('clears the affordance when the list is deleted', async () => {
    const client = makeClient()
    renderEditor(client)
    expect(await screen.findByRole('button', { name: 'Undo last save' })).toBeInTheDocument()

    serveSnapshot(9, false)
    fireEvent.click(screen.getByRole('button', { name: 'Delete' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Delete custom CBL' }))

    await waitFor(() => expect(transport.calls('DELETE /api/v2/reading-lists/9')).toHaveLength(1))
    expect(client.getQueryData(queryKeys.customCBLs.replacementUndo(9))).toBeNull()
  })

  it('clears a stale token and shows the stale message', async () => {
    transport.handlers[UNDO] = () => ({
      status: 409,
      data: { detail: { code: 'replacement_undo_stale', message: 'stale' } },
    })
    const client = makeClient()
    renderEditor(client)
    fireEvent.click(await screen.findByRole('button', { name: 'Undo last save' }))

    serveSnapshot(9, false)
    expect(await screen.findByRole('alert')).toHaveTextContent('Undo is no longer available.')
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Undo last save' })).not.toBeInTheDocument())
    expect(client.getQueryData(queryKeys.customCBLs.replacementUndo(9))).toBeNull()
  })

  it('never adopts a same-named other list token', async () => {
    const client = makeClient()
    // Seed a token for list 9 (same name as list 10) and make the server report
    // no reversible snapshot for list 10.
    client.setQueryData(queryKeys.customCBLs.replacementUndo(9), snapshot)
    serveSnapshot(10, false)
    transport.handlers['GET /api/v2/reading-lists/10'] = () => ({ data: { ...existingList, id: 10, name: existingList.name } })

    renderEditor(client, 10)

    await screen.findByText('Starman #55')
    await waitFor(() => expect(transport.calls(snapshotKey(10)).length).toBeGreaterThan(0))
    expect(screen.queryByRole('button', { name: 'Undo last save' })).not.toBeInTheDocument()
  })
})
