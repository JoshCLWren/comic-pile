import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import { ReadingBoundaryExplanation } from '../components/ReadingBoundaryExplanation'
import { queryKeys } from '../query/queryKeys'
import type { CustomCBLWrite } from '../services/api-custom-cbl'
import { issueCardsApi } from '../services/issueCardsApi'
import type { BoundaryIssue, ReadingBoundaryExplanation as Explanation } from '../services/api-reading-boundaries'
import { computeEntryRequirements } from '../utils/readingListAuthoring'
import { getReadingListProgressIndex } from '../utils/readingListProgress'
import type { LedgerResponse } from '../test/network-budget/requestLedger'
import {
  installReadingListTransport,
  jsonBody,
  listSummary,
  type ReadingListTransport,
} from './testUtils/readingListTransport'

function julixEntries(count = 466) {
  return Array.from({ length: count }, (_, index) => {
    const issueNumber = String(index + 1)
    return {
      id: 10000 + index,
      position: index,
      issue_id: 50000 + index,
      thread_id: 2000 + (index % 37),
      series_name: index % 11 === 0 ? 'JLA' : index % 7 === 0 ? 'Justice League of America' : 'Justice League',
      issue_number: issueNumber,
      status: index < 120 ? 'read' : 'unread',
      is_checkpoint: false,
      gate: 'none' as const,
      skipped: false,
    }
  })
}

const julixList = {
  id: 2,
  user_id: 1,
  name: 'Julix Reading Order',
  description: 'Synthetic 466-entry Julix shape fixture',
  mode: 'strict' as const,
  issue_count: 466,
  created_at: '2026-11-20T00:00:00Z',
  updated_at: '2026-11-20T00:00:00Z',
  entries: julixEntries(),
}

let transport: ReadingListTransport
/** Detail the server returns for `GET /api/v2/reading-lists/2`. */
let servedList: typeof julixList
/** Responses for successive `PUT /api/v2/reading-lists/2` saves. */
let saveResponses: LedgerResponse[]

const saves = () => transport.calls('PUT /api/v2/reading-lists/2')
const savePayload = (index: number) => jsonBody<CustomCBLWrite>(saves()[index]!)

function serveSaves(...responses: LedgerResponse[]) {
  saveResponses = responses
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
      <MemoryRouter><CustomCBLBuilder planId={18} /></MemoryRouter>
    </QueryClientProvider>,
  )
  return { client }
}

/**
 * #4233 A9 integration seam: apply the same two edits the UI makes to the
 * synthetic 466-entry list — insert an unread issue at position 84, then move
 * the original tail to position 83 — and keep read-status identity intact.
 */
function edit4233Entries() {
  const inserted = {
    id: -999001,
    position: 83,
    issue_id: 999001,
    thread_id: 7777,
    series_name: 'JLA Classified',
    issue_number: '1',
    status: 'unread',
    is_checkpoint: false,
    gate: 'none' as const,
    skipped: false,
  }
  const afterInsert = [...julixList.entries]
  afterInsert.splice(83, 0, inserted)
  const afterMove = [...afterInsert]
  const [tail] = afterMove.splice(466, 1)
  afterMove.splice(82, 0, tail!)
  return {
    inserted,
    tail: tail!,
    afterInsert,
    afterMove: afterMove.map((entry, position) => ({ ...entry, position })),
  }
}

/**
 * The strict Roll/Queue frontier is the first unread, unskipped entry. The
 * editor's "Current position"/"Go to next unread" surfaces and the Queue's
 * strict-order blocker both surface this same entry to the reader.
 */
function frontierOf(entries: typeof julixList.entries) {
  const index = getReadingListProgressIndex(entries)
  return { index, position: index + 1, entry: entries[index]! }
}

describe('CustomCBLBuilder Julix 466-entry regression', () => {
  beforeEach(() => {
    vi.resetAllMocks()
    vi.spyOn(issueCardsApi, 'fetchCards').mockResolvedValue([])
    servedList = julixList
    saveResponses = []
    transport = installReadingListTransport({
      'GET /api/v2/reading-lists': () => ({ data: [listSummary(julixList)] }),
      'GET /api/v2/reading-lists/2': () => ({ data: servedList }),
      // The builder reads the saved reader projection for position/eligibility (#6737).
      'GET /api/v2/reading-lists/2/reader': () => ({
        data: {
          entries: servedList.entries.map((entry) => ({
            ...entry,
            availability: entry.status === 'read' ? 'read' : entry.skipped ? 'excluded' : 'available',
            explanation: null,
          })),
        },
      }),
      'GET /api/v2/reading-lists/issue-candidates': () => ({
        data: [{ issue_id: 999001, thread_id: 7777, series_name: 'JLA Classified', issue_number: '1', status: 'unread' }],
      }),
      'PUT /api/v2/reading-lists/2': () => saveResponses.shift(),
      'GET /api/v2/reading-lists/2/replacement-snapshots/latest': () => ({ status: 404, data: { detail: 'No reversible replacement snapshot' } }),
    })
  })

  afterEach(() => {
    const unhandled = transport.ledger.unhandled()
    transport.restore()
    expect(unhandled).toEqual([])
  })

  it('inserts at position 84, moves tail to position 83, saves, reopens, and undoes without altering read status', async () => {
    const { inserted, tail, afterMove } = edit4233Entries()
    const saved = {
      ...julixList,
      updated_at: '2026-11-20T00:05:00Z',
      issue_count: 467,
      entries: afterMove,
    }
    serveSaves({ data: saved }, { data: julixList })

    renderBuilder()
    fireEvent.click(screen.getByRole('button', { name: 'Create or edit custom CBL' }))
    fireEvent.change(await screen.findByLabelText('Custom CBL'), { target: { value: '2' } })
    await screen.findAllByTestId('reading-list-entry')

    // Jump to position 84 and insert before it.
    fireEvent.change(screen.getByLabelText('Jump to reading list position'), { target: { value: '84' } })
    fireEvent.click(screen.getByRole('button', { name: 'Go to position' }))
    const entry84 = screen.getAllByTestId('reading-list-entry').find((el) => within(el).getByTestId('reading-list-entry-title').textContent?.includes('#84'))
    if (!entry84) throw new Error('Expected Julix entry #84 after jumping to position 84')
    fireEvent.click(within(entry84).getByRole('button', { name: /Show settings for/ }))
    fireEvent.click(within(entry84).getByRole('button', { name: 'Insert before' }))
    fireEvent.change(screen.getByLabelText('Search issues for custom CBL'), { target: { value: 'JLA Classified' } })
    fireEvent.click(screen.getByRole('button', { name: 'Find issues' }))
    fireEvent.click(await screen.findByRole('button', { name: /JLA Classified #1/ }))

    // Jump to the tail (now position 467) and move it to position 83.
    fireEvent.change(screen.getByLabelText('Jump to reading list position'), { target: { value: '467' } })
    fireEvent.click(screen.getByRole('button', { name: 'Go to position' }))
    const tailEntry = screen.getAllByTestId('reading-list-entry').find((el) => within(el).getByTestId('reading-list-entry-title').textContent?.includes('#466'))
    if (!tailEntry) throw new Error('Expected original tail entry #466 after insertion')
    fireEvent.click(within(tailEntry).getByRole('button', { name: /Show settings for/ }))
    fireEvent.change(within(tailEntry).getByLabelText(/Move .* to position/), { target: { value: '83' } })
    fireEvent.click(within(tailEntry).getByRole('button', { name: 'Move here' }))

<<<<<<< HEAD
    fireEvent.click(screen.getByRole('button', { name: 'Save changes' }))
    await waitFor(() => expect(mocks.update).toHaveBeenCalled())
    const payload = mocks.update.mock.calls[0][1]
=======
    fireEvent.click(screen.getByRole('button', { name: 'Save custom CBL' }))
    await waitFor(() => expect(saves()).toHaveLength(1))
    const payload = savePayload(0)
>>>>>>> origin/main
    expect(payload.issue_ids).toHaveLength(467)
    expect(payload.issue_ids[82]).toBe(tail.issue_id)
    expect(payload.issue_ids[83]).toBe(julixList.entries[82]!.issue_id)
    expect(payload.issue_ids[84]).toBe(inserted.issue_id)
    expect(payload.issue_ids).toContain(50000 + 465)
    expect(payload.expected_updated_at).toBe(julixList.updated_at)

    // Reopen saved list and undo: ordering returns to original, read status unchanged.
    servedList = saved
    fireEvent.change(screen.getByLabelText('Custom CBL'), { target: { value: '2' } })
    await screen.findByText('JLA Classified #1')

    fireEvent.click(screen.getByRole('button', { name: 'Undo last save' }))
    await waitFor(() => expect(saves()).toHaveLength(2))
    const undoPayload = savePayload(1)
    expect(undoPayload.issue_ids).toHaveLength(466)
    expect(undoPayload.issue_ids[0]).toBe(50000)
    expect(undoPayload.issue_ids[120]).toBe(50000 + 120)
    expect(undoPayload.expected_updated_at).toBe(saved.updated_at)
  })

  it('retains the draft revision after a background refetch and refreshes explicitly after a stale write', async () => {
    const user = userEvent.setup()
    const { client } = renderBuilder()
    await user.click(screen.getByRole('button', { name: 'Create or edit custom CBL' }))
    await user.selectOptions(await screen.findByLabelText('Custom CBL'), '2')
    await screen.findAllByTestId('reading-list-entry')

    const name = screen.getByLabelText('Name', { exact: true })
    await user.clear(name)
    await user.type(name, 'Local draft')
    const newer = { ...julixList, name: 'Remote edit', updated_at: '2026-11-20T00:10:00Z' }
    servedList = newer
    act(() => {
      client.setQueryData(queryKeys.customCBLs.detail(2), newer)
    })
    expect(name).toHaveValue('Local draft')
    serveSaves({
      status: 409,
      data: { detail: { code: 'reading_list_stale_write', message: 'Reading list changed' } },
    })

<<<<<<< HEAD
    await user.click(screen.getByRole('button', { name: 'Save changes' }))
    await waitFor(() => expect(mocks.update).toHaveBeenCalledTimes(1))
    expect(mocks.update.mock.calls[0][1].expected_updated_at).toBe(julixList.updated_at)
=======
    await user.click(screen.getByRole('button', { name: 'Save custom CBL' }))
    await waitFor(() => expect(saves()).toHaveLength(1))
    expect(savePayload(0).expected_updated_at).toBe(julixList.updated_at)
>>>>>>> origin/main
    await user.click(await screen.findByRole('button', { name: 'Refresh latest list' }))
    await waitFor(() => expect(screen.getByLabelText('Name', { exact: true })).toHaveValue('Remote edit'))
    expect(screen.getByRole('button', { name: 'Save changes' })).toBeDisabled()
  })

  it('supports keyboard insertion and move controls', async () => {
    const user = userEvent.setup()
    renderBuilder()
    await user.click(screen.getByRole('button', { name: 'Create or edit custom CBL' }))
    await user.selectOptions(await screen.findByLabelText('Custom CBL'), '2')
    await screen.findAllByTestId('reading-list-entry')

    const firstEntry = screen.getAllByTestId('reading-list-entry')[0]
    const settings = within(firstEntry).getByRole('button', { name: /Show settings for/ })
    settings.focus()
    await user.keyboard('{Enter}')
    const insertBefore = within(firstEntry).getByRole('button', { name: 'Insert before' })
    insertBefore.focus()
    await user.keyboard('{Enter}')
    expect(screen.getByText(/Next added issue will be inserted before position \d+/)).toBeInTheDocument()
  })

  it('moves an entry before/after another issue position and supports insert-after', async () => {
    const user = userEvent.setup()
    renderBuilder()
    await user.click(screen.getByRole('button', { name: 'Create or edit custom CBL' }))
    await user.selectOptions(await screen.findByLabelText('Custom CBL'), '2')
    await screen.findAllByTestId('reading-list-entry')

    const firstEntry = screen.getAllByTestId('reading-list-entry')[0]
    await user.click(within(firstEntry).getByRole('button', { name: /Show settings for/ }))
    await user.click(within(firstEntry).getByRole('button', { name: 'Insert after' }))
    expect(screen.getByText(/Next added issue will be inserted after position 1/)).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Cancel insert point' }))
    expect(screen.queryByText(/Next added issue will be inserted after position 1/)).not.toBeInTheDocument()

    // Move entry 1 to after issue position 3
    const getFirst = () => screen.getAllByTestId('reading-list-entry')[0]
    const relativeInput = within(getFirst()).getByLabelText(/Move .* relative to issue position/)
    fireEvent.change(relativeInput, { target: { value: '3' } })
    await waitFor(() => {
      expect(within(getFirst()).getByRole('button', { name: 'Move after issue' })).toBeEnabled()
    })
    await user.click(within(getFirst()).getByRole('button', { name: 'Move after issue' }))
    await waitFor(() => {
      expect(screen.getAllByTestId('reading-list-entry').length).toBeGreaterThan(0)
    })

    // Move an entry before issue position 1
    const secondEntry = screen.getAllByTestId('reading-list-entry')[1]
    if (within(secondEntry).queryByRole('button', { name: /Show settings for/ })) {
      await user.click(within(secondEntry).getByRole('button', { name: /Show settings for/ }))
    }
    const relativeInput2 = within(secondEntry).getByLabelText(/Move .* relative to issue position/)
    fireEvent.change(relativeInput2, { target: { value: '1' } })
    await waitFor(() => {
      expect(within(secondEntry).getByRole('button', { name: 'Move before issue' })).toBeEnabled()
    })
    await user.click(within(secondEntry).getByRole('button', { name: 'Move before issue' }))
    await waitFor(() => {
      expect(screen.getAllByTestId('reading-list-entry').length).toBeGreaterThan(0)
    })
  })

  // #4233 A9: the same 466-entry insert/move/save/reopen/Undo scenario must
  // move the strict Roll/Queue frontier (first unread, unskipped entry) while
  // ratings and read history stay byte-for-byte unchanged.
  it('moves the strict Roll/Queue frontier through insert 84, move tail to 83, save/reopen/Undo without changing ratings or reads', async () => {
    const { tail, inserted, afterMove } = edit4233Entries()
    const saved = {
      ...julixList,
      updated_at: '2026-11-20T00:05:00Z',
      issue_count: 467,
      entries: afterMove,
    }
    serveSaves({ data: saved }, { data: julixList })

    renderBuilder()
    fireEvent.click(screen.getByRole('button', { name: 'Create or edit custom CBL' }))
    fireEvent.change(await screen.findByLabelText('Custom CBL'), { target: { value: '2' } })
    await screen.findAllByTestId('reading-list-entry')

    // Strict frontier before the edit: #121 is the first unread entry.
    expect(frontierOf(julixList.entries)).toMatchObject({
      position: 121,
      entry: { issue_id: 50000 + 120, status: 'unread' },
    })
    expect(screen.getByText(/Current position: next unread is #121 · Justice League #121 \(unread\)\./)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Go to next unread · #121' })).toBeVisible()

    // Insert the unread search result at position 84: it becomes the frontier.
    fireEvent.change(screen.getByLabelText('Jump to reading list position'), { target: { value: '84' } })
    fireEvent.click(screen.getByRole('button', { name: 'Go to position' }))
    const entry84 = screen.getAllByTestId('reading-list-entry').find((el) => within(el).getByTestId('reading-list-entry-title').textContent?.includes('#84'))
    if (!entry84) throw new Error('Expected Julix entry #84 after jumping')
    fireEvent.click(within(entry84).getByRole('button', { name: /Show settings for/ }))
    fireEvent.click(within(entry84).getByRole('button', { name: 'Insert before' }))
    fireEvent.change(screen.getByLabelText('Search issues for custom CBL'), { target: { value: 'JLA Classified' } })
    fireEvent.click(screen.getByRole('button', { name: 'Find issues' }))
    fireEvent.click(await screen.findByRole('button', { name: /JLA Classified #1/ }))

    expect(frontierOf([...julixList.entries.slice(0, 83), inserted, ...julixList.entries.slice(83)])).toMatchObject({
      position: 84,
      entry: { issue_id: 999001, status: 'unread' },
    })
    expect(screen.getByText(/Current position: next unread is #84 · JLA Classified #1 \(unread\)\./)).toBeInTheDocument()
    expect(screen.getByText(/First unread before save: Justice League #121\. After save: JLA Classified #1\./)).toBeInTheDocument()

    // Move the original tail to position 83: the tail is now the frontier.
    fireEvent.change(screen.getByLabelText('Jump to reading list position'), { target: { value: '467' } })
    fireEvent.click(screen.getByRole('button', { name: 'Go to position' }))
    const tailEntry = screen.getAllByTestId('reading-list-entry').find((el) => within(el).getByTestId('reading-list-entry-title').textContent?.includes('#466'))
    if (!tailEntry) throw new Error('Expected original tail entry #466 after insertion')
    fireEvent.click(within(tailEntry).getByRole('button', { name: /Show settings for/ }))
    const moveInput = within(tailEntry).getByLabelText(/Move .* to position/)
    fireEvent.change(moveInput, { target: { value: '83' } })
    fireEvent.click(within(tailEntry).getByRole('button', { name: 'Move here' }))

    expect(frontierOf(afterMove)).toMatchObject({ position: 83, entry: { issue_id: tail.issue_id, status: 'unread' } })
    expect(screen.getByText(/Current position: next unread is #83 · Justice League #466 \(unread\)\./)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Go to next unread · #83' })).toBeVisible()
    expect(screen.getByText(/First unread before save: Justice League #121\. After save: Justice League #466\./)).toBeInTheDocument()
    const statusById = new Map(julixList.entries.map((entry) => [entry.issue_id, entry.status]))
    const strictWaits = computeEntryRequirements('strict', afterMove)
    const lastUnread = [...afterMove].reverse().find((entry) => entry.status === 'unread' && !entry.skipped)!
    const unreadWaits = (strictWaits.get(lastUnread.issue_id) ?? []).filter((id) => statusById.get(id) === 'unread')
    expect(unreadWaits[0]).toBe(tail.issue_id)

<<<<<<< HEAD
    fireEvent.click(screen.getByRole('button', { name: 'Save changes' }))
    await waitFor(() => expect(mocks.update).toHaveBeenCalled())
    const payload = mocks.update.mock.calls[0][1]
=======
    fireEvent.click(screen.getByRole('button', { name: 'Save custom CBL' }))
    await waitFor(() => expect(saves()).toHaveLength(1))
    const payload = savePayload(0)
>>>>>>> origin/main
    expect(payload.issue_ids).toHaveLength(467)
    expect(payload.issue_ids[82]).toBe(tail.issue_id)
    expect(payload.issue_ids[84]).toBe(inserted.issue_id)
    expect(payload.expected_updated_at).toBe(julixList.updated_at)
    // The write carries ordering/gates/concurrency only: no rating or read-status mutation.
    expect(payload).not.toHaveProperty('status')
    expect(payload).not.toHaveProperty('rating')
    expect(JSON.stringify(payload)).not.toMatch(/"rating"|"last_rating"|"status"/)
    // Reopened list: the frontier is still the moved tail and every persisted
    // read status/issue ID is unchanged (the one new entry is the insertion).
    const expectedOrder = [
      ...julixList.entries.slice(0, 82),
      tail,
      julixList.entries[82]!,
      inserted,
      ...julixList.entries.slice(83, 465),
    ]
    expect(expectedOrder).toHaveLength(467)
    expect(saved.entries.map((entry) => ({ issue_id: entry.issue_id, status: entry.status }))).toEqual(
      expectedOrder.map((entry) => ({ issue_id: entry.issue_id, status: entry.status })),
    )

    servedList = saved
    fireEvent.change(screen.getByLabelText('Custom CBL'), { target: { value: '2' } })
    await screen.findByText('JLA Classified #1')
    expect(screen.getByRole('button', { name: 'Go to next unread · #83' })).toBeVisible()

    fireEvent.click(screen.getByRole('button', { name: 'Undo last save' }))
    await waitFor(() => expect(saves()).toHaveLength(2))
    const undoPayload = savePayload(1)
    expect(undoPayload.issue_ids).toHaveLength(466)
    expect(undoPayload.issue_ids[0]).toBe(50000)
    expect(undoPayload.issue_ids[120]).toBe(50000 + 120)
    expect(undoPayload).not.toHaveProperty('rating')
    expect(await screen.findByText(/Current position: next unread is #121 · Justice League #121 \(unread\)\./)).toBeInTheDocument()
  })

  // #4233 A9: the same saved frontier must drive the Queue's canonical strict
  // reading-boundary surface, whose editor link sends the reader to the list.
  it('shows the moved tail as the Queue strict-order frontier without changing read status', async () => {
    const { tail, afterMove } = edit4233Entries()
    const statusById = new Map(julixList.entries.map((entry) => [entry.issue_id, entry.status]))
    const frontier = frontierOf(afterMove)
    expect(frontier.entry.issue_id).toBe(tail.issue_id)
    const laterUnread = [...afterMove].reverse().find((entry) => entry.status === 'unread' && !entry.skipped)!
    const unreadWaits = (computeEntryRequirements('strict', afterMove).get(laterUnread.issue_id) ?? [])
      .filter((id) => statusById.get(id) === 'unread')
    expect(unreadWaits[0]).toBe(frontier.entry.issue_id)
    for (const entry of afterMove) {
      if (entry.issue_id === 999001) continue
      expect(entry.status).toBe(statusById.get(entry.issue_id))
      expect('rating' in entry).toBe(false)
    }

    const waitingOn: BoundaryIssue = {
      issue_id: frontier.entry.issue_id,
      thread_id: frontier.entry.thread_id,
      thread_title: frontier.entry.series_name,
      issue_number: frontier.entry.issue_number,
      label: `${frontier.entry.series_name} #${frontier.entry.issue_number}`,
      volume_label: null,
      reading_lists: [],
    }
    const explanation: Explanation = {
      thread_id: laterUnread.thread_id,
      state: 'blocked',
      summary: `${laterUnread.series_name} #${laterUnread.issue_number} waits on strict order.`,
      blockers: [{
        kind: 'strict_order',
        origin: 'reading_list',
        reason: `Strict order in ${julixList.name}: read ${waitingOn.label} first`,
        waiting_on: [waitingOn],
        editor: { kind: 'reading_list', list_id: julixList.id, label: julixList.name },
      }],
    }
    render(<MemoryRouter><ReadingBoundaryExplanation compact explanation={explanation} /></MemoryRouter>)

    expect(screen.getByRole('link', {
      name: `Open ${waitingOn.thread_title} issue #${waitingOn.issue_number}`,
    })).toHaveAttribute('href', `/thread/${waitingOn.thread_id}?issue=${waitingOn.issue_id}#issue-${waitingOn.issue_id}`)
    expect(screen.getByRole('link', { name: `Edit ${julixList.name}` })).toHaveAttribute('href', `/reading-lists/${julixList.id}`)
    expect(screen.queryByText(/rating/i)).not.toBeInTheDocument()
  })
})
