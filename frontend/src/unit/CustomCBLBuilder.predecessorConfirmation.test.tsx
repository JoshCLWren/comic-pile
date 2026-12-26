import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import type { AxiosAdapter } from 'axios'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import type { CustomCBL, CustomCBLWrite, ReadingListPredecessorChange } from '../services/api-custom-cbl'
import api from '../services/api'
import { issueCardsApi } from '../services/issueCardsApi'
import {
  installNetworkLedger,
  type LedgerResponse,
  type NetworkLedger,
} from '../test/network-budget/requestLedger'
import {
  makeMixedChanges,
  makeSeriesSkipChanges,
  makeUltimateUniverseList,
  UBP_THREAD_ID,
  ubpEntryIds,
} from './fixtures/ultimateUniverseConfirmation'

const LIST_PATH = '/api/v2/reading-lists'
const originalAdapter = api.defaults.adapter

/** One answer to a Reading List save: the saved list, or the server's 409. */
type SaveAnswer = { saved: CustomCBL } | { confirm: ReadingListPredecessorChange[] }

let ledger: NetworkLedger
let currentList: CustomCBL
let saveAnswers: SaveAnswer[] = []
let saveBodies: CustomCBLWrite[] = []

function saveReply(): LedgerResponse {
  // The last answer repeats once the queue is down to one.
  const next = saveAnswers.length > 1 ? saveAnswers.shift() : saveAnswers[0]
  if (!next) return { status: 500, data: { detail: 'no save answer queued' } }
  if ('saved' in next) return { data: next.saved }
  return confirmationError(next.confirm)
}

function installTransport() {
  ledger = installNetworkLedger(api, {
    handlers: {
      // The builder reads the reader's preferred default list mode on mount (#7229).
      'GET /api/v2/users/me/preferences': () => ({ data: { user_id: 1, default_reading_list_mode: currentList.mode } }),
      [`GET ${LIST_PATH}`]: () => ({ data: [{
        id: currentList.id,
        name: currentList.name,
        description: currentList.description,
        mode: currentList.mode,
        issue_count: currentList.issue_count,
        updated_at: currentList.updated_at,
      }] }),
      [`GET ${LIST_PATH}/${currentList.id}`]: () => ({ data: currentList }),
      // The builder reads the saved reader projection for position/eligibility (#6737).
      [`GET ${LIST_PATH}/${currentList.id}/reader`]: () => ({ data: { entries: currentList.entries.map((entry) => ({ ...entry, availability: entry.status === 'read' ? 'read' : entry.skipped ? 'excluded' : 'available', explanation: null })) } }),
      [`PUT ${LIST_PATH}/${currentList.id}`]: saveReply,
      // No reversible replacement exists for this list.
      [`GET ${LIST_PATH}/${currentList.id}/replacement-snapshots/latest`]: () => ({ status: 404, data: { detail: 'Not Found' } }),
    },
  })
  // SAFETY: the ledger installs an axios adapter on the client it is given.
  const ledgerAdapter = api.defaults.adapter as AxiosAdapter
  api.defaults.adapter = (config) => {
    if (config.method === 'put' && config.url === `/v2/reading-lists/${currentList.id}`) {
      // SAFETY: the builder sends a CustomCBLWrite body on every Reading List save.
      saveBodies.push(JSON.parse(String(config.data)) as CustomCBLWrite)
    }
    return ledgerAdapter(config)
  }
}

function renderBuilder() {
  const client = new QueryClient({
    defaultOptions: {
      queries: { staleTime: 30_000, gcTime: 5 * 60_000, refetchOnWindowFocus: false, retry: false },
      mutations: { retry: false },
    },
  })
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter><CustomCBLBuilder /></MemoryRouter>
    </QueryClientProvider>,
  )
}

function confirmationError(changes: ReadingListPredecessorChange[]): LedgerResponse {
  return {
    status: 409,
    data: {
      detail: {
        code: 'reading_list_predecessor_confirmation_required',
        predecessor_changes: changes,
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
  fireEvent.click(screen.getByRole('button', { name: 'Create or edit custom list' }))
  fireEvent.change(await screen.findByLabelText('Custom list'), {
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
    fetchCards.mockReset()
    fetchCards.mockResolvedValue([])
    list = makeUltimateUniverseList()
    currentList = list
    saveAnswers = []
    saveBodies = []
    installTransport()
  })

  afterEach(() => {
    expect(ledger.unhandled().filter((request) => request !== 'GET /api/v2/auth/csrf')).toEqual([])
    api.defaults.adapter = originalAdapter
  })

  it('summarizes the reported whole-series skip without per-issue dependency rows', async () => {
    const changes = makeSeriesSkipChanges(list)
    saveAnswers = [{ confirm: changes }, { saved: withSeriesSkipped(list) }]
    renderBuilder()
    await openEditorWithList(list)
    skipWholeReportedSeries()
    fireEvent.click(screen.getByRole('button', { name: 'Save changes' }))

    const dialog = await screen.findByRole('dialog', { name: 'Confirm waiting changes' })
    expect(within(dialog).getByText('Skip Ultimate Black Panther in Ultimate Universe?'))
      .toBeInTheDocument()
    expect(dialog).toHaveTextContent('23 entries in this list will be skipped (12 already read, 11 unread)')
    expect(dialog).toHaveTextContent('does not remove issues from My Comics or your collection')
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
    await waitFor(() => expect(saveBodies).toHaveLength(2))
    const confirmedWrite = saveBodies[1]!
    expect(confirmedWrite.confirmed_predecessor_changes).toEqual(changes)
    expect(confirmedWrite.issue_ids).toEqual(list.entries.map((entry) => entry.issue_id))
    expect(confirmedWrite.entry_intents?.[ubpEntryIds(list)[0]!]).toEqual({ gate: 'none', skipped: true })
  })

  it('routes a same-tick confirm through the shared save lock instead of racing a second write', async () => {
    const changes = makeSeriesSkipChanges(list)
    saveAnswers = [{ confirm: changes }, { saved: withSeriesSkipped(list) }]
    renderBuilder()
    await openEditorWithList(list)
    skipWholeReportedSeries()
    fireEvent.click(screen.getByRole('button', { name: 'Save changes' }))

    const dialog = await screen.findByRole('dialog', { name: 'Confirm waiting changes' })
    const confirm = within(dialog).getByRole('button', { name: 'Confirm and save' })
    // Two activations in one tick, before React can re-render the button as
    // pending. The guard, not the rendered disabled state, must drop the second.
    act(() => {
      confirm.dispatchEvent(new MouseEvent('click', { bubbles: true }))
      confirm.dispatchEvent(new MouseEvent('click', { bubbles: true }))
    })
    await waitFor(() =>
      expect(screen.queryByRole('dialog', { name: 'Confirm waiting changes' })).not.toBeInTheDocument(),
    )
    // The initial save plus exactly one confirmed retry; a second confirmed PUT
    // would mean the confirmation path bypassed the lock.
    expect(saveBodies).toHaveLength(2)
    expect(saveBodies[1]!.confirmed_predecessor_changes).toEqual(changes)
  })

  it('leaves the draft and persisted list untouched when the confirmation is cancelled', async () => {
    saveAnswers = [{ confirm: makeSeriesSkipChanges(list) }]
    renderBuilder()
    await openEditorWithList(list)
    skipWholeReportedSeries()
    fireEvent.click(screen.getByRole('button', { name: 'Save changes' }))

    const dialog = await screen.findByRole('dialog', { name: 'Confirm waiting changes' })
    fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }))
    await waitFor(() =>
      expect(screen.queryByRole('dialog', { name: 'Confirm waiting changes' })).not.toBeInTheDocument(),
    )
    expect(saveBodies).toHaveLength(1)
    expect(screen.getByLabelText('Skip Ultimate Black Panther series in this list')).toBeChecked()
  })

  it('names a strict/loose mode change made in the same save, and not when the mode is unchanged', async () => {
    saveAnswers = [{ confirm: makeSeriesSkipChanges(list) }]
    renderBuilder()
    await openEditorWithList(list)
    skipWholeReportedSeries()
    fireEvent.click(screen.getByRole('button', { name: 'Save changes' }))
    const unchanged = await screen.findByRole('dialog', { name: 'Confirm waiting changes' })
    expect(unchanged).not.toHaveTextContent('changes the wait mode')
    fireEvent.click(within(unchanged).getByRole('button', { name: 'Cancel' }))
    await waitFor(() =>
      expect(screen.queryByRole('dialog', { name: 'Confirm waiting changes' })).not.toBeInTheDocument(),
    )

    fireEvent.click(screen.getByRole('radio', { name: /^Strict/ }))
    fireEvent.click(screen.getByRole('button', { name: 'Save changes' }))
    const dialog = await screen.findByRole('dialog', { name: 'Confirm waiting changes' })
    expect(dialog).toHaveTextContent('This save also changes the wait mode.')
    await waitFor(() => expect(saveBodies).toHaveLength(2))
    expect(saveBodies[1]!.mode).toBe('strict')
  })

  it('groups mixed and newly imposed waits instead of hiding them behind the skip headline', async () => {
    saveAnswers = [{ confirm: makeMixedChanges(list) }]
    renderBuilder()
    await openEditorWithList(list)
    skipWholeReportedSeries()
    fireEvent.click(screen.getByRole('button', { name: 'Save changes' }))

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
    saveAnswers = [{ saved: skipped }, { confirm: makeSeriesSkipChanges(list) }, { saved: skipped }]
    renderBuilder()
    await openEditorWithList(list)
    skipWholeReportedSeries()
    fireEvent.click(screen.getByRole('button', { name: 'Save changes' }))
    await screen.findByText('Custom list saved.')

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
    await waitFor(() => expect(saveBodies).toHaveLength(3))
    expect(saveBodies[2]!.issue_ids).toEqual(list.entries.map(entry => entry.issue_id))
    expect(saveBodies[2]!.confirmed_predecessor_changes)
      .toEqual(makeSeriesSkipChanges(list))
  })
})
