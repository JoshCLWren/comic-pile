import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import ReadingListSaveBar from '../components/ReadingListSaveBar'
import { issueCardsApi } from '../services/issueCardsApi'
import type { LedgerResponse } from '../test/network-budget/requestLedger'
import { existingList } from './fixtures/customCblFixture'
import { installReadingListTransport, jsonBody, listSummary, type ReadingListTransport } from './testUtils/readingListTransport'

const PUT = 'PUT /api/v2/reading-lists/9'
let transport: ReadingListTransport

function renderEditor() {
  const client = new QueryClient({
    defaultOptions: {
      queries: { staleTime: 30_000, gcTime: 5 * 60_000, refetchOnWindowFocus: false, retry: false },
      mutations: { retry: false },
    },
  })
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter><CustomCBLBuilder initialListId={9} lockListSelection /></MemoryRouter>
    </QueryClientProvider>,
  )
}

/** The saved reader projection the editor reads for position and eligibility. */
function readerProjection() {
  return {
    entries: existingList.entries.map((entry) => ({
      ...entry,
      availability: entry.status === 'read' ? 'read' : entry.skipped ? 'excluded' : 'available',
      explanation: null,
    })),
  }
}

beforeEach(() => {
  vi.resetAllMocks()
  vi.spyOn(issueCardsApi, 'fetchCards').mockResolvedValue([])
  transport = installReadingListTransport({
    'GET /api/v2/reading-lists': () => ({ data: [listSummary(existingList)] }),
    'GET /api/v2/reading-lists/9': () => ({ data: existingList }),
    'GET /api/v2/reading-lists/9/reader': () => ({ data: readerProjection() }),
    'GET /api/v2/reading-lists/9/replacement-snapshots/latest': () => ({ status: 404, data: { detail: 'No reversible replacement' } }),
  })
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

describe('Reading List viewport save bar', () => {
  it('mounts a viewport-fixed bar with clean, disabled actions', async () => {
    renderEditor()

    const bar = await screen.findByTestId('reading-list-save-bar')
    expect(bar).toHaveClass('fixed')
    expect(bar.className).not.toContain('sticky')
    expect(bar.className).toContain('bottom-[calc(var(--mobile-nav-height)+env(safe-area-inset-bottom))]')
    expect(screen.getByText('No unsaved changes')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Save changes' })).toBeDisabled()
    expect(screen.getByRole('button', { name: 'Discard changes' })).toBeDisabled()
    expect(screen.getByTestId('reading-list-save-bar-spacer')).toHaveAttribute('aria-hidden', 'true')
  })

  it('marks a series-skip edit unsaved, then discards back to the saved draft', async () => {
    renderEditor()
    await screen.findByText('Starman #55')
    expect(screen.getByText('No unsaved changes')).toBeInTheDocument()

    fireEvent.click(screen.getByLabelText('Skip Starman series in this list'))
    expect(screen.getByText('Unsaved changes')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Save changes' })).toBeEnabled()
    expect(screen.getByLabelText('Skip Starman series in this list')).toBeChecked()

    fireEvent.click(screen.getByRole('button', { name: 'Discard changes' }))
    await waitFor(() => expect(screen.getByText('No unsaved changes')).toBeInTheDocument())
    expect(screen.getByRole('button', { name: 'Save changes' })).toBeDisabled()
    expect(screen.getByLabelText('Skip Starman series in this list')).not.toBeChecked()
  })

  it('sends exactly one PUT for a same-tick double activation and announces the saved state', async () => {
    let settle!: (response: LedgerResponse) => void
    const inFlight = new Promise<LedgerResponse>((resolve) => { settle = resolve })
    transport.handlers[PUT] = () => inFlight
    renderEditor()
    await screen.findByText('Starman #55')
    fireEvent.click(screen.getByLabelText('Skip Starman series in this list'))

    const save = screen.getByRole('button', { name: 'Save changes' })
    act(() => {
      save.dispatchEvent(new MouseEvent('click', { bubbles: true }))
      save.dispatchEvent(new MouseEvent('click', { bubbles: true }))
    })
    await waitFor(() => expect(transport.calls(PUT)).toHaveLength(1))
    expect(jsonBody(transport.calls(PUT)[0]!)).toMatchObject({
      name: existingList.name,
      issue_ids: [26360, 30001],
      entry_intents: {
        26360: { gate: 'none', skipped: true },
        30001: { gate: 'none', skipped: false },
      },
      expected_updated_at: existingList.updated_at,
    })
    expect(screen.getByText('Saving changes…')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Save changes' })).toBeDisabled()

    settle({
      data: {
        ...existingList,
        updated_at: '2026-09-14T05:00:00Z',
        entries: existingList.entries.map((entry) => entry.thread_id === 180 ? { ...entry, skipped: true } : entry),
      },
    })
    expect(await screen.findByText('Changes saved')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Save changes' })).toBeDisabled()
    expect(transport.calls(PUT)).toHaveLength(1)
  })

  it('keeps the draft editable and reports failure when the save fails', async () => {
    transport.handlers[PUT] = () => ({ status: 500, data: { detail: 'Save exploded' } })
    renderEditor()
    await screen.findByText('Starman #55')
    fireEvent.click(screen.getByLabelText('Skip Starman series in this list'))
    fireEvent.click(screen.getByRole('button', { name: 'Save changes' }))

    expect(await screen.findByText('Save failed')).toBeInTheDocument()
    expect(screen.getByLabelText('Skip Starman series in this list')).toBeChecked()
    expect(screen.getByLabelText('Name')).toBeEnabled()
    expect(screen.getByRole('button', { name: 'Save changes' })).toBeEnabled()

    fireEvent.change(screen.getByLabelText('Name'), { target: { value: 'Renamed after failure' } })
    expect(screen.getByLabelText('Name')).toHaveValue('Renamed after failure')
    expect(screen.getByLabelText('Skip Starman series in this list')).toBeChecked()
  })

  it('disables Save while the draft has no name', async () => {
    renderEditor()
    await screen.findByText('Starman #55')

    fireEvent.change(screen.getByLabelText('Name'), { target: { value: '' } })
    expect(screen.getByText('Unsaved changes')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Save changes' })).toBeDisabled()

    fireEvent.change(screen.getByLabelText('Name'), { target: { value: 'Renamed list' } })
    expect(screen.getByRole('button', { name: 'Save changes' })).toBeEnabled()
  })

  it('coalesces two same-tick activations before React can re-render', () => {
    const onSave = vi.fn()
    render(
      <ReadingListSaveBar
        dirty name="List" saving={false} saveFailed={false} saved={false}
        onSave={onSave} onDiscard={vi.fn()}
      />,
    )
    const save = screen.getByRole('button', { name: 'Save changes' })
    act(() => {
      save.dispatchEvent(new MouseEvent('click', { bubbles: true }))
      save.dispatchEvent(new MouseEvent('click', { bubbles: true }))
    })
    expect(onSave).toHaveBeenCalledTimes(1)
  })
})
