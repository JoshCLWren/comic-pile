import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { cleanup, render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import ContainerQueueActions from '../components/ContainerQueueActions'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'

type ExcludedResponder = (threadIds: number[]) => LedgerResponse | Promise<LedgerResponse>
type MembershipsResponder = (body: { thread_ids: number[]; exclude_list_id?: number }) => LedgerResponse | Promise<LedgerResponse>
type BulkResponder = (body: unknown) => LedgerResponse | Promise<LedgerResponse>

let transport: ReadingListTransport
let excludedResponder: ExcludedResponder
let membershipsResponder: MembershipsResponder
let bulkExcludeResponder: BulkResponder
let bulkRestoreResponder: BulkResponder

function excludedCalls() { return transport.calls('POST /api/v2/queue-exclusions/status:check') }
function membershipCalls() { return transport.calls('POST /api/v2/reading-lists/memberships:check') }
function bulkExcludeCalls() { return transport.calls('POST /api/v2/queue-exclusions') }
function bulkRestoreCalls() { return transport.calls('POST /api/v2/queue-exclusions/restore') }

function renderActions(props?: Partial<Parameters<typeof ContainerQueueActions>[0]>) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  return render(
    <QueryClientProvider client={client}>
      <ContainerQueueActions
        sourceKind="reading_list"
        sourceId={7}
        sourceName="Test List"
        memberThreads={[
          { id: 1, title: 'Alpha' },
          { id: 2, title: 'Beta' },
          { id: 3, title: 'Gamma' },
        ]}
        {...props}
      />
    </QueryClientProvider>,
  )
}

beforeEach(() => {
  excludedResponder = () => ({ data: { excluded_thread_ids: [0, 3], active_thread_ids: [1, 2] } })
  membershipsResponder = () => ({ data: { thread_ids: [2] } })
  bulkExcludeResponder = () => ({ data: { group: { id: 11 }, excluded_thread_ids: [1] } })
  bulkRestoreResponder = () => ({ data: { restored_thread_ids: [3] } })
  const handlers: HandlerMap = {
    'POST /api/v2/queue-exclusions/status:check': (request) => {
      const body = jsonBody<{ thread_ids: number[] }>(request)
      return excludedResponder(body.thread_ids)
    },
    'POST /api/v2/reading-lists/memberships:check': (request) => membershipsResponder(jsonBody(request)),
    'POST /api/v2/queue-exclusions': (request) => bulkExcludeResponder(jsonBody(request)),
    'POST /api/v2/queue-exclusions/restore': (request) => bulkRestoreResponder(jsonBody(request)),
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  cleanup()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

describe('ContainerQueueActions', () => {
  it('renders nothing when there are no member threads', () => {
    const { container } = renderActions({ memberThreads: [] })
    expect(container).toBeEmptyDOMElement()
  })

  it('checks membership in bounded batches for large containers', async () => {
    const memberThreads = Array.from({ length: 4501 }, (_, index) => ({
      id: index + 1,
      title: `Series ${index + 1}`,
    }))
    excludedResponder = (threadIds) => ({
      data: { excluded_thread_ids: [], active_thread_ids: threadIds },
    })
    membershipsResponder = () => ({ data: { thread_ids: [] } })

    const user = userEvent.setup()
    renderActions({ memberThreads })

    await user.click(await screen.findByRole('button', { name: 'Remove all series from My Comics' }))

    await waitFor(() => expect(membershipCalls().length).toBeGreaterThan(0))
    expect(membershipCalls().length).toBeGreaterThan(4)
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Remove from My Comics' })).toBeEnabled(),
    )
  })

  it('removes selected series after overlap checks complete', async () => {
    let resolveMemberships!: (response: LedgerResponse) => void
    membershipsResponder = () => new Promise<LedgerResponse>((resolve) => {
      resolveMemberships = resolve
    })

    const user = userEvent.setup()
    renderActions()

    await waitFor(() => expect(excludedCalls()).toHaveLength(1))
    expect(jsonBody<{ thread_ids: number[] }>(excludedCalls()[0]!)).toEqual({ thread_ids: [1, 2, 3] })
    await user.click(await screen.findByRole('button', { name: 'Remove all series from My Comics' }))

    expect(await screen.findByText(/Checking for series in other active lists/)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Remove from My Comics' })).toBeDisabled()
    resolveMemberships({ data: { thread_ids: [2] } })
    await waitFor(() =>
      expect(screen.queryByText(/Checking for series in other active lists/)).not.toBeInTheDocument(),
    )

    // Beta (id 2) is in another list and should be keepable; keep it.
    const keep = await screen.findByLabelText('Keep in My Comics')
    await user.click(keep)
    await user.click(screen.getByRole('button', { name: 'Remove from My Comics' }))

    await waitFor(() => {
      expect(bulkExcludeCalls()).toHaveLength(1)
      expect(jsonBody(bulkExcludeCalls()[0]!)).toEqual({
        thread_ids: [1],
        source: { kind: 'reading_list', id: 7, name: 'Test List' },
      })
    })
  })

  it('blocks removal when overlap checks fail and allows retry', async () => {
    let attempts = 0
    let resolveManualRetry!: (response: LedgerResponse) => void
    membershipsResponder = () => {
      attempts += 1
      if (attempts <= 2) throw new Error('boom')
      return new Promise<LedgerResponse>((resolve) => {
        resolveManualRetry = resolve
      })
    }

    const user = userEvent.setup()
    renderActions()

    await user.click(await screen.findByRole('button', { name: 'Remove all series from My Comics' }))
    await waitFor(() => expect(membershipCalls()).toHaveLength(2))
    expect(
      await screen.findByText(/Could not check whether these series belong to other active lists/),
    ).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Remove from My Comics' })).toBeDisabled()

    await user.click(screen.getByRole('button', { name: 'Try again' }))
    await waitFor(() => expect(membershipCalls()).toHaveLength(3))
    resolveManualRetry({ data: { thread_ids: [] } })
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Remove from My Comics' })).not.toBeDisabled(),
    )
  })

  it('restores excluded members from the container', async () => {
    const user = userEvent.setup()
    renderActions()

    await waitFor(() => expect(excludedCalls()).toHaveLength(1))
    expect(jsonBody<{ thread_ids: number[] }>(excludedCalls()[0]!)).toEqual({ thread_ids: [1, 2, 3] })
    await user.click(await screen.findByRole('button', { name: 'Restore all to My Comics' }))
    await user.click(screen.getByRole('button', { name: 'Restore to My Comics' }))

    await waitFor(() => {
      expect(bulkRestoreCalls()).toHaveLength(1)
      expect(jsonBody(bulkRestoreCalls()[0]!)).toEqual({ thread_ids: [3] })
    })
  })

  it('shows member-status error and retries excluded lookup', async () => {
    let attempts = 0
    excludedResponder = () => {
      attempts += 1
      if (attempts === 1) throw new Error('nope')
      return { data: { excluded_thread_ids: [3], active_thread_ids: [1, 2] } }
    }
    const user = userEvent.setup()
    renderActions()

    expect(await screen.findByText(/Could not determine which series are currently in My Comics/)).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Try again' }))

    await waitFor(() => expect(excludedCalls()).toHaveLength(2))
    await waitFor(() => expect(screen.queryByText(/Could not determine which series are currently in My Comics/)).not.toBeInTheDocument())
  })

  it('handles remove and restore mutation failures and cancel actions', async () => {
    let excludeAttempts = 0
    let restoreAttempts = 0
    bulkExcludeResponder = () => {
      excludeAttempts += 1
      if (excludeAttempts === 1) return { status: 500, data: { detail: 'remove failed' } }
      return { data: { group: { id: 11 }, excluded_thread_ids: [1] } }
    }
    bulkRestoreResponder = () => {
      restoreAttempts += 1
      if (restoreAttempts === 1) return { status: 500, data: { detail: 'restore failed' } }
      return { data: { restored_thread_ids: [3] } }
    }
    const user = userEvent.setup()
    renderActions()

    await waitFor(() => expect(excludedCalls().length).toBeGreaterThan(0))
    await user.click(await screen.findByRole('button', { name: 'Remove all series from My Comics' }))
    const removeConfirm = await screen.findByRole('button', { name: 'Remove from My Comics' })
    await waitFor(() => expect(removeConfirm).not.toBeDisabled())
    await user.click(removeConfirm)
    expect(await screen.findByText('remove failed')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Remove all series from My Comics' })).not.toBeInTheDocument())

    await user.click(screen.getByRole('button', { name: 'Restore all to My Comics' }))
    const restoreConfirm = await screen.findByRole('button', { name: 'Restore to My Comics' })
    await user.click(restoreConfirm)
    expect(await screen.findByText('restore failed')).toBeInTheDocument()
  })

  it('falls back to the default copy when a mutation error carries no detail', async () => {
    let excludeAttempts = 0
    let restoreAttempts = 0
    bulkExcludeResponder = () => {
      excludeAttempts += 1
      if (excludeAttempts === 1) throw new Error('')
      return { data: { group: { id: 11 }, excluded_thread_ids: [1] } }
    }
    bulkRestoreResponder = () => {
      restoreAttempts += 1
      if (restoreAttempts === 1) throw new Error('')
      return { data: { restored_thread_ids: [3] } }
    }
    const user = userEvent.setup()
    renderActions()

    await waitFor(() => expect(excludedCalls().length).toBeGreaterThan(0))
    await user.click(await screen.findByRole('button', { name: 'Remove all series from My Comics' }))
    const removeConfirm = await screen.findByRole('button', { name: 'Remove from My Comics' })
    await waitFor(() => expect(removeConfirm).not.toBeDisabled())
    await user.click(removeConfirm)
    expect(
      await screen.findByText('Could not remove these series from My Comics.'),
    ).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Cancel' }))

    await user.click(screen.getByRole('button', { name: 'Restore all to My Comics' }))
    const restoreConfirm = await screen.findByRole('button', { name: 'Restore to My Comics' })
    await user.click(restoreConfirm)
    expect(
      await screen.findByText('Could not restore these series to My Comics.'),
    ).toBeInTheDocument()
  })

  it('labels the confirmation buttons while each mutation is in flight', async () => {
    let resolveRemove: (response: LedgerResponse) => void = () => {}
    let resolveRestore: (response: LedgerResponse) => void = () => {}
    let excludeAttempts = 0
    let restoreAttempts = 0
    bulkExcludeResponder = () => {
      excludeAttempts += 1
      if (excludeAttempts === 1) {
        return new Promise<LedgerResponse>((resolve) => {
          resolveRemove = resolve
        })
      }
      return { data: { group: { id: 11 }, excluded_thread_ids: [1] } }
    }
    bulkRestoreResponder = () => {
      restoreAttempts += 1
      if (restoreAttempts === 1) {
        return new Promise<LedgerResponse>((resolve) => {
          resolveRestore = resolve
        })
      }
      return { data: { restored_thread_ids: [3] } }
    }
    const user = userEvent.setup()
    renderActions()

    await waitFor(() => expect(excludedCalls().length).toBeGreaterThan(0))
    await user.click(await screen.findByRole('button', { name: 'Remove all series from My Comics' }))
    const removeConfirm = await screen.findByRole('button', { name: 'Remove from My Comics' })
    await waitFor(() => expect(removeConfirm).not.toBeDisabled())
    await user.click(removeConfirm)
    expect(await screen.findByRole('button', { name: 'Removing…' })).toBeDisabled()
    resolveRemove({ data: { group: { id: 11 }, excluded_thread_ids: [1] } })
    await waitFor(() =>
      expect(screen.queryByRole('dialog', { name: 'Remove all series from My Comics' })).not.toBeInTheDocument(),
    )

    await user.click(screen.getByRole('button', { name: 'Restore all to My Comics' }))
    const restoreConfirm = await screen.findByRole('button', { name: 'Restore to My Comics' })
    await waitFor(() => expect(restoreConfirm).not.toBeDisabled())
    await user.click(restoreConfirm)
    expect(await screen.findByRole('button', { name: 'Restoring…' })).toBeDisabled()
    resolveRestore({ data: { restored_thread_ids: [3] } })
    await waitFor(() =>
      expect(screen.queryByRole('dialog', { name: 'Restore all to My Comics' })).not.toBeInTheDocument(),
    )
  })

  it('shows empty remove/restore states when all members are already in the opposite state', async () => {
    excludedResponder = () => ({ data: { excluded_thread_ids: [1, 2] } })
    const user = userEvent.setup()
    renderActions({ memberThreads: [{ id: 1, title: 'Alpha' }, { id: 2, title: 'Beta' }] })

    await waitFor(() => expect(excludedCalls()).toHaveLength(1))
    expect(jsonBody<{ thread_ids: number[] }>(excludedCalls()[0]!)).toEqual({ thread_ids: [1, 2] })
    expect(await screen.findByRole('button', { name: 'Remove all series from My Comics' })).toBeDisabled()
    await user.click(screen.getByRole('button', { name: 'Restore all to My Comics' }))
    expect(await screen.findByText(/Restore every excluded series from this collection/)).toBeInTheDocument()
  })

  it('uses only canonical list overlap and excludes the current list by stable id', async () => {
    excludedResponder = () => ({ data: { excluded_thread_ids: [], active_thread_ids: [1, 2, 3] } })
    membershipsResponder = () => ({ data: { thread_ids: [2] } })
    const user = userEvent.setup()
    renderActions({ sourceId: 15, sourceName: 'Canonical list' })
    await user.click(await screen.findByRole('button', { name: 'Remove all series from My Comics' }))
    const confirm = await screen.findByRole('button', { name: 'Remove from My Comics' })
    await waitFor(() => expect(confirm).toBeEnabled())
    expect(membershipCalls()).toHaveLength(1)
    expect(jsonBody(membershipCalls()[0]!)).toEqual({ thread_ids: [1, 2, 3], exclude_list_id: 15 })
    await user.click(await screen.findByLabelText('Keep in My Comics'))
    await user.click(confirm)
    await waitFor(() => expect(bulkExcludeCalls()).toHaveLength(1))
    expect(jsonBody(bulkExcludeCalls()[0]!)).toEqual({
      thread_ids: [1, 3], source: { kind: 'reading_list', id: 15, name: 'Canonical list' },
    })
  })

  it('does not offer completed non-excluded series for removal', async () => {
    excludedResponder = () => ({ data: { excluded_thread_ids: [], active_thread_ids: [1] } })
    membershipsResponder = () => ({ data: { thread_ids: [] } })
    const user = userEvent.setup()
    renderActions()

    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Remove all series from My Comics' })).toBeEnabled(),
    )
    await user.click(screen.getByRole('button', { name: 'Remove all series from My Comics' }))
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Remove from My Comics' })).toBeEnabled(),
    )
    expect(screen.getByText('1 of 1 series will be removed.')).toBeInTheDocument()
    expect(screen.queryByText('Beta')).not.toBeInTheDocument()
    expect(screen.queryByText('Gamma')).not.toBeInTheDocument()
  })

  it('disables queue actions while member status is loading', () => {
    excludedResponder = () => new Promise<LedgerResponse>(() => {})
    renderActions()
    expect(screen.getByRole('button', { name: 'Remove all series from My Comics' })).toBeDisabled()
    expect(screen.getByRole('button', { name: 'Restore all to My Comics' })).toBeDisabled()
  })

  it('closes the remove modal with the dialog close control', async () => {
    const user = userEvent.setup()
    renderActions()

    await user.click(await screen.findByRole('button', { name: 'Remove all series from My Comics' }))
    await screen.findByRole('button', { name: 'Remove from My Comics' })
    await user.click(screen.getByRole('button', { name: 'Close modal' }))

    await waitFor(() =>
      expect(screen.queryByRole('button', { name: 'Remove from My Comics' })).not.toBeInTheDocument(),
    )
  })

  it('closes the restore modal with cancel and the dialog close control', async () => {
    const user = userEvent.setup()
    renderActions()

    await user.click(await screen.findByRole('button', { name: 'Restore all to My Comics' }))
    await screen.findByRole('button', { name: 'Restore to My Comics' })
    await user.click(screen.getByRole('button', { name: 'Cancel' }))
    await waitFor(() =>
      expect(screen.queryByRole('button', { name: 'Restore to My Comics' })).not.toBeInTheDocument(),
    )

    await user.click(screen.getByRole('button', { name: 'Restore all to My Comics' }))
    await screen.findByRole('button', { name: 'Restore to My Comics' })
    await user.click(screen.getByRole('button', { name: 'Close modal' }))
    await waitFor(() =>
      expect(screen.queryByRole('button', { name: 'Restore to My Comics' })).not.toBeInTheDocument(),
    )
  })
})
