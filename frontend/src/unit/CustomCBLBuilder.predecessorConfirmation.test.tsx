import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import type { CustomCBL, ReadingListPredecessorChange } from '../services/api-custom-cbl'
import { issueCardsApi } from '../services/issueCardsApi'
import {
  makeMixedChanges,
  makeSeriesSkipChanges,
  makeUltimateUniverseList,
  UBP_THREAD_ID,
  ubpEntryIds,
} from './fixtures/ultimateUniverseConfirmation'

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

function renderBuilder() {
  const client = new QueryClient({
    defaultOptions: {
      queries: { staleTime: 30_000, gcTime: 5 * 60_000, refetchOnWindowFocus: false, retry: false },
      mutations: { retry: false },
    },
  })
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter><CustomCBLBuilder planId={18} /></MemoryRouter>
    </QueryClientProvider>,
  )
}

function confirmationError(changes: ReadingListPredecessorChange[]) {
  return {
    isAxiosError: true,
    response: {
      status: 409,
      data: {
        detail: {
          code: 'reading_list_predecessor_confirmation_required',
          predecessor_changes: changes,
        },
      },
    },
  }
}

function withSeriesSkipped(list: CustomCBL): CustomCBL {
  return {
    ...list,
    entries: list.entries.map((entry) =>
      entry.thread_id === UBP_THREAD_ID ? { ...entry, skipped: true } : entry,
    ),
  }
}

async function openEditorWithList(list: CustomCBL) {
  fireEvent.click(screen.getByRole('button', { name: 'Create or edit custom CBL' }))
  fireEvent.change(await screen.findByLabelText('Custom CBL'), {
    target: { value: String(list.id) },
  })
  await screen.findByText('Ultimate Black Panther #1')
}

function skipWholeReportedSeries() {
  fireEvent.click(screen.getByLabelText('Skip Ultimate Black Panther series in this list'))
}

describe('Reading List wait confirmation', () => {
  const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards')
  let list: CustomCBL

  beforeEach(() => {
    vi.resetAllMocks()
    fetchCards.mockResolvedValue([])
    list = makeUltimateUniverseList()
    mocks.list.mockResolvedValue([{
      id: list.id,
      name: list.name,
      description: list.description,
      mode: list.mode,
      issue_count: list.issue_count,
      updated_at: list.updated_at,
    }])
    mocks.get.mockResolvedValue(list)
    mocks.replacementUndoSnapshot.mockResolvedValue(null)
    cblMocks.discover.mockResolvedValue([])
    cblMocks.preview.mockResolvedValue(null)
  })

  it('summarizes the reported whole-series skip without per-issue dependency rows', async () => {
    const changes = makeSeriesSkipChanges(list)
    mocks.update
      .mockRejectedValueOnce(confirmationError(changes))
      .mockResolvedValueOnce(withSeriesSkipped(list))
    renderBuilder()
    await openEditorWithList(list)
    skipWholeReportedSeries()
    fireEvent.click(screen.getByRole('button', { name: 'Save custom CBL' }))

    const dialog = await screen.findByRole('dialog', { name: 'Confirm waiting changes' })
    expect(within(dialog).getByText('Skip Ultimate Black Panther in Ultimate Universe?'))
      .toBeInTheDocument()
    expect(dialog).toHaveTextContent('23 entries in this list will be skipped (12 already read, 11 unread)')
    expect(dialog).toHaveTextContent('does not remove issues from your queue or collection')
    expect(dialog).toHaveTextContent('Read history and ratings are not changed')

    // No raw predecessor arrays, per-issue rows or expandable dependency dump.
    expect(dialog).not.toHaveTextContent('The Ultimates #7')
    expect(dialog).not.toHaveTextContent('Ultimate Doom #1')
    expect(dialog).not.toHaveTextContent('was waiting on')
    expect(within(dialog).queryByRole('list', { name: 'Waiting changes' })).not.toBeInTheDocument()
    expect(within(dialog).queryByRole('button', { name: /show|expand|details/i })).not.toBeInTheDocument()

    // Bounded copy plus a sticky action footer: no dependency wall to scroll
    // through before either action is reachable at phone or desktop sizes.
    const summary = within(dialog).getByTestId('wait-confirmation')
    expect(summary.textContent?.length ?? 0).toBeLessThan(700)
    expect(within(dialog).queryAllByRole('listitem').length).toBeLessThanOrEqual(4)
    const actions = within(dialog).getByTestId('wait-confirmation-actions')
    expect(actions).toHaveClass('sticky', 'bottom-0')
    expect(within(actions).getByRole('button', { name: 'Cancel' })).toBeVisible()
    expect(within(actions).getByRole('button', { name: 'Confirm and save' })).toBeVisible()

    fireEvent.click(within(actions).getByRole('button', { name: 'Confirm and save' }))
    await waitFor(() => expect(mocks.update).toHaveBeenCalledTimes(2))
    const [confirmedListId, confirmedWrite] = mocks.update.mock.calls[1]!
    expect(confirmedListId).toBe(list.id)
    expect(confirmedWrite.confirmed_predecessor_changes).toEqual(changes)
    expect(confirmedWrite.issue_ids).toEqual(list.entries.map((entry) => entry.issue_id))
    expect(confirmedWrite.entry_intents[ubpEntryIds(list)[0]!]).toEqual({ gate: 'none', skipped: true })
  })

  it('leaves the draft and persisted list untouched when the confirmation is cancelled', async () => {
    mocks.update.mockRejectedValueOnce(confirmationError(makeSeriesSkipChanges(list)))
    renderBuilder()
    await openEditorWithList(list)
    skipWholeReportedSeries()
    fireEvent.click(screen.getByRole('button', { name: 'Save custom CBL' }))

    const dialog = await screen.findByRole('dialog', { name: 'Confirm waiting changes' })
    fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }))
    await waitFor(() =>
      expect(screen.queryByRole('dialog', { name: 'Confirm waiting changes' })).not.toBeInTheDocument(),
    )
    expect(mocks.update).toHaveBeenCalledTimes(1)
    expect(screen.getByLabelText('Skip Ultimate Black Panther series in this list')).toBeChecked()
  })

  it('names a strict/loose mode change made in the same save, and not when the mode is unchanged', async () => {
    mocks.update.mockRejectedValue(confirmationError(makeSeriesSkipChanges(list)))
    renderBuilder()
    await openEditorWithList(list)
    skipWholeReportedSeries()
    fireEvent.click(screen.getByRole('button', { name: 'Save custom CBL' }))
    const unchanged = await screen.findByRole('dialog', { name: 'Confirm waiting changes' })
    expect(unchanged).not.toHaveTextContent('changes the wait mode')
    fireEvent.click(within(unchanged).getByRole('button', { name: 'Cancel' }))
    await waitFor(() =>
      expect(screen.queryByRole('dialog', { name: 'Confirm waiting changes' })).not.toBeInTheDocument(),
    )

    fireEvent.click(screen.getByRole('radio', { name: /^Strict/ }))
    fireEvent.click(screen.getByRole('button', { name: 'Save custom CBL' }))
    const dialog = await screen.findByRole('dialog', { name: 'Confirm waiting changes' })
    expect(dialog).toHaveTextContent('This save also changes the wait mode.')
    expect(mocks.update.mock.calls[1]![1].mode).toBe('strict')
  })

  it('groups mixed and newly imposed waits instead of hiding them behind the skip headline', async () => {
    mocks.update.mockRejectedValueOnce(confirmationError(makeMixedChanges(list)))
    renderBuilder()
    await openEditorWithList(list)
    skipWholeReportedSeries()
    fireEvent.click(screen.getByRole('button', { name: 'Save custom CBL' }))

    const dialog = await screen.findByRole('dialog', { name: 'Confirm waiting changes' })
    expect(within(dialog).getByText('Skip Ultimate Black Panther in Ultimate Universe?'))
      .toBeInTheDocument()
    const waits = within(dialog).getByRole('region', { name: 'Waiting change summary' })
    const waitItems = within(waits).getAllByRole('listitem')
    expect(waitItems.length).toBeLessThanOrEqual(3)
    expect(waits).toHaveTextContent('gain new waits')
    expect(waits).toHaveTextContent('no longer wait')
    expect(waits).toHaveTextContent('different waits')
    expect(waits).not.toHaveTextContent('The Ultimates #7')
    expect(within(dialog).getByTestId('wait-confirmation-actions')).toHaveClass('sticky', 'bottom-0')
  })

  it('uses the same compact summary for the Undo wait confirmation', async () => {
    const saved = withSeriesSkipped(list)
    // The saved list also reordered survivors, removed a row and edited a gate.
    const skipped = { ...saved, entries: saved.entries.slice(1).reverse().map((entry, index) =>
      ({ ...entry, position: index + 1, gate: index === 0 ? 'hold' as const : entry.gate })) }
    let currentList = list
    mocks.get.mockImplementation(() => Promise.resolve(currentList))
    mocks.update
      .mockResolvedValueOnce(skipped)
      .mockRejectedValueOnce(confirmationError(makeSeriesSkipChanges(list)))
      .mockResolvedValueOnce(skipped)
    renderBuilder()
    await openEditorWithList(list)
    skipWholeReportedSeries()
    fireEvent.click(screen.getByRole('button', { name: 'Save custom CBL' }))
    await screen.findByText('Custom CBL saved.')

    currentList = skipped
    fireEvent.click(await screen.findByRole('button', { name: 'Undo last save' }))
    const dialog = await screen.findByRole('dialog', { name: 'Confirm undo waiting changes' })
    expect(within(dialog).getByText('Restore Ultimate Black Panther in Ultimate Universe?'))
      .toBeInTheDocument()
    expect(dialog).toHaveTextContent('22 entries will stop being skipped (11 already read, 11 unread)')
    expect(dialog).toHaveTextContent('adds 1 entry, reorders the list, and changes wait settings for 1 entry')
    expect(dialog).not.toHaveTextContent('The other entries keep their order')
    expect(dialog).not.toHaveTextContent('The Ultimates #7')
    expect(dialog).not.toHaveTextContent('was waiting on')
    const actions = within(dialog).getByTestId('wait-confirmation-actions')
    expect(actions).toHaveClass('sticky', 'bottom-0')
    expect(within(actions).getByRole('button', { name: 'Cancel' })).toBeVisible()
    expect(within(actions).getByRole('button', { name: 'Confirm and restore' })).toBeVisible()

    fireEvent.click(within(actions).getByRole('button', { name: 'Confirm and restore' }))
    await waitFor(() => expect(mocks.update).toHaveBeenCalledTimes(3))
    expect(mocks.update.mock.calls[2]![1].issue_ids).toEqual(list.entries.map(entry => entry.issue_id))
    expect(mocks.update.mock.calls[2]![1].confirmed_predecessor_changes)
      .toEqual(makeSeriesSkipChanges(list))
  })
})
