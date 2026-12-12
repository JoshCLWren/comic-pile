import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import { issueCardsApi } from '../services/issueCardsApi'
import type { CustomCBLEntry, CustomCBLWrite } from '../services/api-custom-cbl'
import { existingList } from './fixtures/customCblFixture'

const mocks = vi.hoisted(() => ({
  list: vi.fn(),
  get: vi.fn(),
  create: vi.fn(),
  update: vi.fn(),
  delete: vi.fn(),
  searchIssues: vi.fn(),
  apply: vi.fn(),
  exportXml: vi.fn(),
  replacementUndoSnapshot: vi.fn(),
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

const SERIES = [
  { name: 'Ultimate Black Panther', threadId: 701, count: 23 },
  { name: 'Ultimate Spider-Man', threadId: 702, count: 30 },
  { name: 'Ultimates', threadId: 703, count: 27 },
  { name: 'X-Men', threadId: 704, count: 25 },
  { name: 'Fantastic Four', threadId: 705, count: 25 },
]

/**
 * Owned synthetic five-page fixture: 130 entries across five series, including
 * the 23-entry Ultimate Black Panther volume from the reported walkthrough.
 */
function buildLongList() {
  let position = 0
  const entries: CustomCBLEntry[] = SERIES.flatMap((series) =>
    Array.from({ length: series.count }, (_, issueIndex) => {
      const entry: CustomCBLEntry = {
        id: 1000 + position,
        position,
        issue_id: 500000 + position,
        thread_id: series.threadId,
        series_name: series.name,
        issue_number: String(issueIndex + 1),
        status: 'unread',
        is_checkpoint: false,
        gate: 'none',
        skipped: false,
      }
      position += 1
      return entry
    }),
  )
  return {
    ...existingList,
    id: 9,
    name: '130-issue synthetic list',
    description: null,
    issue_count: entries.length,
    entries,
  }
}

function listSummary(list: ReturnType<typeof buildLongList>) {
  return {
    id: list.id,
    name: list.name,
    description: list.description,
    mode: list.mode,
    issue_count: list.issue_count,
    updated_at: list.updated_at,
  }
}

function applySavedIntents(list: ReturnType<typeof buildLongList>, payload: CustomCBLWrite) {
  return {
    ...list,
    updated_at: '2026-09-14T04:00:00Z',
    entries: list.entries.map((entry) => ({
      ...entry,
      gate: payload.entry_intents?.[entry.issue_id]?.gate ?? 'none',
      skipped: payload.entry_intents?.[entry.issue_id]?.skipped ?? false,
    })),
  }
}

function renderBuilder() {
  const client = new QueryClient({
    defaultOptions: {
      queries: { staleTime: 30_000, gcTime: 5 * 60_000, refetchOnWindowFocus: false, retry: false },
      mutations: { retry: false },
    },
  })
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter><CustomCBLBuilder planId={18} /></MemoryRouter>
    </QueryClientProvider>,
  )
}

async function openLongList() {
  fireEvent.click(screen.getByRole('button', { name: 'Create or edit custom CBL' }))
  fireEvent.change(await screen.findByLabelText('Custom CBL'), { target: { value: '9' } })
  await screen.findByText('Ultimate Black Panther #1')
}

describe('saved-list editor persistent save bar', () => {
  const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards')
  let longList = buildLongList()

  beforeEach(() => {
    vi.resetAllMocks()
    longList = buildLongList()
    fetchCards.mockResolvedValue([])
    mocks.list.mockResolvedValue([listSummary(longList)])
    mocks.get.mockImplementation(async () => longList)
    mocks.update.mockImplementation(async (_id: number, payload: CustomCBLWrite) => {
      longList = applySavedIntents(longList, payload)
      return longList
    })
    mocks.replacementUndoSnapshot.mockResolvedValue(null)
    cblMocks.discover.mockResolvedValue([])
    cblMocks.preview.mockResolvedValue(null)
  })

  it('keeps page 2 series edits visible, saves the exact full draft and restores it on reopen', async () => {
    const first = renderBuilder()
    await openLongList()

    // Page 2 of five: the reader is far from both ends of the 130-entry list.
    fireEvent.click(screen.getAllByRole('button', { name: 'Next 30' })[0])
    expect(screen.getByText(/Page 2 of 5/)).toBeInTheDocument()

    const blackPanther = screen.getByLabelText('Skip Ultimate Black Panther series in this list')
    fireEvent.click(blackPanther)
    expect(screen.getByText('23 of 23 skipped in this list')).toBeInTheDocument()
    expect(screen.getByTestId('reading-list-save-status')).toHaveTextContent('Unsaved changes')
    const save = screen.getByRole('button', { name: 'Save custom CBL' })
    expect(save).toBeEnabled()

    fireEvent.click(save)
    await waitFor(() => expect(mocks.update).toHaveBeenCalledTimes(1))
    // SAFETY: the mocked update is called with (id, CustomCBLWrite), so the second argument is the save payload.
    const payload = mocks.update.mock.calls[0]![1] as CustomCBLWrite
    expect(payload.issue_ids).toEqual(longList.entries.map((entry) => entry.issue_id))
    expect(payload.issue_ids).toHaveLength(130)
    const blackPantherIds = longList.entries
      .filter((entry) => entry.series_name === 'Ultimate Black Panther')
      .map((entry) => entry.issue_id)
    for (const issueId of blackPantherIds) {
      expect(payload.entry_intents?.[issueId]).toEqual({ gate: 'none', skipped: true })
    }
    // Unrelated series keep their persisted intent.
    expect(payload.entry_intents?.[longList.entries[23]!.issue_id]).toEqual({ gate: 'none', skipped: false })
    expect(payload.expected_updated_at).toBe(existingList.updated_at)
    expect(await screen.findByTestId('reading-list-save-status')).toHaveTextContent('Saved')
    expect(screen.getByRole('button', { name: 'Save custom CBL' })).toBeDisabled()

    // Reopening the editor reads the persisted draft, not local component state.
    first.unmount()
    renderBuilder()
    await openLongList()
    expect(screen.getByLabelText('Skip Ultimate Black Panther series in this list')).toBeChecked()
    expect(screen.getByLabelText('Skip Ultimate Spider-Man series in this list')).not.toBeChecked()
    expect(screen.getByTestId('reading-list-save-status')).toHaveTextContent('No unsaved changes')
  })

  it('reports a failed save in the bar, keeps the draft, and discards only on request', async () => {
    mocks.update.mockRejectedValueOnce({
      isAxiosError: true,
      response: { status: 500, data: { detail: { message: 'Server exploded' } } },
    })
    renderBuilder()
    await openLongList()

    fireEvent.click(screen.getByLabelText('Skip Ultimate Black Panther series in this list'))
    fireEvent.click(screen.getByRole('button', { name: 'Save custom CBL' }))

    await waitFor(() =>
      expect(screen.getByTestId('reading-list-save-status')).toHaveTextContent('Save failed'),
    )
    expect(screen.getByRole('alert')).toHaveTextContent('Server exploded')
    expect(screen.getByLabelText('Skip Ultimate Black Panther series in this list')).toBeChecked()
    expect(screen.getByRole('button', { name: 'Save custom CBL' })).toBeEnabled()

    fireEvent.click(screen.getByRole('button', { name: 'Discard changes' }))
    expect(screen.getByLabelText('Skip Ultimate Black Panther series in this list')).not.toBeChecked()
    expect(screen.getByTestId('reading-list-save-status')).toHaveTextContent('No unsaved changes')
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
  })

  it('keeps the prerequisite confirmation contract on the save-bar path', async () => {
    const predecessorChange = {
      issue_id: 500000,
      issue_name: 'Ultimate Black Panther #1',
      before_issue_ids: [],
      before_issue_names: [],
      after_issue_ids: [500023],
      after_issue_names: ['Ultimate Spider-Man #1'],
    }
    mocks.update.mockRejectedValueOnce({
      isAxiosError: true,
      response: { status: 409, data: { detail: {
        code: 'reading_list_predecessor_confirmation_required',
        message: 'Confirm the changed waits',
        predecessor_changes: [predecessorChange],
      } } },
    }).mockRejectedValueOnce({
      isAxiosError: true,
      response: { status: 409, data: { detail: {
        code: 'reading_list_predecessor_confirmation_required',
        message: 'Confirm the changed waits',
        predecessor_changes: [predecessorChange],
      } } },
    })
    renderBuilder()
    await openLongList()

    fireEvent.click(screen.getByLabelText('Skip Ultimate Black Panther series in this list'))
    fireEvent.click(screen.getByRole('button', { name: 'Save custom CBL' }))

    const dialog = await screen.findByRole('dialog', { name: 'Confirm waiting changes' })
    expect(within(dialog).getByLabelText('Waiting changes')).toHaveTextContent(
      'Ultimate Black Panther #1',
    )
    expect(screen.getByTestId('reading-list-save-status')).toHaveTextContent(
      'Confirm the waiting changes to save',
    )
    fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }))
    await waitFor(() =>
      expect(screen.getByTestId('reading-list-save-status')).toHaveTextContent('Unsaved changes'),
    )

    fireEvent.click(screen.getByRole('button', { name: 'Save custom CBL' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Confirm and save' }))
    await waitFor(() => expect(mocks.update).toHaveBeenCalledTimes(3))
    expect(mocks.update.mock.calls[2]![1]).toMatchObject({
      confirmed_predecessor_changes: [predecessorChange],
    })
    expect(await screen.findByTestId('reading-list-save-status')).toHaveTextContent('Saved')
  })
})
