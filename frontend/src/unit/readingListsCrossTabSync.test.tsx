import { act, cleanup, fireEvent, render, renderHook, screen, waitFor } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { PropsWithChildren } from 'react'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import { useUpdateThread } from '../hooks/useThread'
import { notifyThreadMetadataChanged, subscribeToCrossTabChanges } from '../query/crossTabDataSync'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import type { IssueCard } from '../services/issueCardsApi'
import { isObject } from '../utils/runtimeChecks'
import { existingList } from './fixtures/customCblFixture'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'

type GetResponder = () => LedgerResponse | Promise<LedgerResponse>
type UpdateResponder = () => LedgerResponse | Promise<LedgerResponse>
type CardsResponder = (issueIds: number[]) => LedgerResponse | Promise<LedgerResponse>

let transport: ReadingListTransport
let getResponder: GetResponder
let updateResponder: UpdateResponder
let cardsResponder: CardsResponder
let readerTitleResponder: () => string

function getCalls() { return transport.calls('GET /api/v2/reading-lists/9') }
function updateCalls() { return transport.calls('PATCH /api/v2/threads/10008446') }
function cardsWereRequestedWith(issueIds: number[]) {
  return transport.calls('POST /api/v2/issues/cards')
    .some((c) => JSON.stringify(jsonBody<{ issue_ids: number[] }>(c).issue_ids) === JSON.stringify(issueIds))
}

/** Mirrors the browser API: one channel per tab, delivered to every other tab. */
class FakeBroadcastChannel {
  static channels = new Set<FakeBroadcastChannel>()

  readonly name: string
  private readonly listeners = new Set<(event: MessageEvent<unknown>) => void>()

  constructor(name: string) {
    this.name = name
    FakeBroadcastChannel.channels.add(this)
  }

  addEventListener(type: string, listener: (event: MessageEvent<unknown>) => void): void {
    if (type === 'message') this.listeners.add(listener)
  }

  removeEventListener(type: string, listener: (event: MessageEvent<unknown>) => void): void {
    if (type === 'message') this.listeners.delete(listener)
  }

  postMessage(data: unknown): void {
    for (const channel of FakeBroadcastChannel.channels) {
      if (channel === this || channel.name !== this.name) continue
      for (const listener of [...channel.listeners]) {
        // SAFETY: the fake mirrors the browser API by delivering the payload as event.data.
        listener({ data } as MessageEvent<unknown>)
      }
    }
  }

  close(): void {
    FakeBroadcastChannel.channels.delete(this)
    this.listeners.clear()
  }

  static reset(): void {
    FakeBroadcastChannel.channels.clear()
  }
}

const OLD_TITLE = 'Astro City (2013)'
const NEW_TITLE = 'Astro City (2013) Renamed 20261126'

function listWithTitle(title: string) {
  return {
    ...existingList,
    id: 9,
    issue_count: 1,
    updated_at: '2026-11-26T00:00:00Z',
    entries: [
      {
        id: 91,
        position: 0,
        issue_id: 26360,
        thread_id: 10008446,
        series_name: title,
        issue_number: '13',
        status: 'unread',
        is_checkpoint: false,
        gate: 'none',
        skipped: false,
      },
    ],
  }
}

function titleSequence() {
  let attempts = 0
  return () => {
    attempts += 1
    return attempts === 1 ? OLD_TITLE : NEW_TITLE
  }
}

function renamedListResponder() {
  const nextTitle = titleSequence()
  return () => ({ data: listWithTitle(nextTitle()) })
}

function newClient(): QueryClient {
  return new QueryClient({
    defaultOptions: {
      queries: {
        staleTime: 30_000,
        gcTime: 5 * 60_000,
        refetchOnWindowFocus: false,
        retry: false,
      },
      mutations: { retry: false },
    },
  })
}

function renderBuilder(client: QueryClient = newClient()) {
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <CustomCBLBuilder initialListId={9} lockListSelection />
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

function announceOtherTab(): Promise<void> {
  return act(async () => {
    const otherTab = new BroadcastChannel('comic-pile-data')
    otherTab.postMessage({ type: 'thread-metadata-changed', senderId: 'other-tab' })
    otherTab.close()
    await Promise.resolve()
  })
}

beforeEach(() => {
  FakeBroadcastChannel.reset()
  vi.stubGlobal('BroadcastChannel', FakeBroadcastChannel)
  getResponder = () => ({ data: listWithTitle(OLD_TITLE) })
  updateResponder = () => ({ data: { id: 10008446, title: NEW_TITLE } })
  cardsResponder = () => ({ data: { items: [] } })
  readerTitleResponder = () => OLD_TITLE
  const handlers: HandlerMap = {
    'GET /api/v2/reading-lists': () => ({
      data: [{
        id: 9,
        name: existingList.name,
        description: existingList.description,
        mode: existingList.mode,
        issue_count: 1,
        updated_at: '2026-11-26T00:00:00Z',
      }],
    }),
    'GET /api/v2/reading-lists/9': () => getResponder(),
    'GET /api/v2/reading-lists/9/reader': () => ({
      data: {
        list_id: 9,
        name: existingList.name,
        mode: existingList.mode,
        entries: [{
          id: 91,
          position: 0,
          issue_id: 26360,
          thread_id: 10008446,
          series_name: readerTitleResponder(),
          issue_number: '13',
          status: 'unread',
          gate: 'none',
          skipped: false,
          is_checkpoint: false,
          availability: 'available',
          checkpoint_target_issue_ids: [],
        }],
      },
    }),
    'GET /api/v2/reading-lists/9/replacement-snapshots/latest': () => ({ data: null }),
    'PATCH /api/v2/threads/10008446': () => updateResponder(),
    'POST /api/v2/issues/cards': (request) => {
      const body = jsonBody<{ issue_ids: number[] }>(request)
      return cardsResponder(body.issue_ids)
    },
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  cleanup()
  transport.restore()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
  expect(unhandled).toEqual([])
})

it('refreshes Reading List titles when another tab renames a Thread (#5862)', async () => {
  getResponder = renamedListResponder()
  readerTitleResponder = titleSequence()
  renderBuilder()
  expect(await screen.findByLabelText(`Skip ${OLD_TITLE} series in this list`)).toBeInTheDocument()

  await announceOtherTab()

  // The skip control, banner, and issue rows all render the draft's series_name.
  expect(await screen.findByLabelText(`Skip ${NEW_TITLE} series in this list`)).toBeInTheDocument()
  expect(screen.queryByLabelText(`Skip ${OLD_TITLE} series in this list`)).not.toBeInTheDocument()
  expect(screen.queryAllByText(/Astro City \(2013\) #13/)).toHaveLength(0)
  expect(screen.getAllByText(/Renamed 20261126 #13/).length).toBeGreaterThan(0)
  expect(screen.getByText(/Current position: next unread is #1 · .*Renamed 20261126 #13/)).toBeInTheDocument()
  expect(getCalls()).toHaveLength(2)
})

it('refreshes cached issue-card titles when another tab renames a Thread (#5862)', async () => {
  const client = newClient()
  const oldCard: IssueCard = {
    issue_id: 26360,
    thread_id: 10008446,
    thread_title: OLD_TITLE,
    issue_number: '13',
    status: 'unread',
    mapping_state: 'unmapped',
    has_confirmed_identity: false,
  }
  // Issue rows prefer the cached card's thread_title over the list entry's
  // series_name, so this stale card is what keeps the old title visible even
  // after the Reading List itself is refreshed (#5862).
  client.setQueryData(queryKeys.issueCards.list([26360]), [oldCard])
  cardsResponder = () => ({ data: { items: [{ ...oldCard, thread_title: NEW_TITLE }] } })
  getResponder = renamedListResponder()
  readerTitleResponder = titleSequence()

  renderBuilder(client)
  // The shared card mounts only when its row is intentionally expanded (#6736).
  fireEvent.click(await screen.findByRole('button', { name: `Show settings for ${OLD_TITLE} #13` }))
  expect(
    await screen.findByRole('article', { name: `Issue ${OLD_TITLE} #13` }),
  ).toBeInTheDocument()

  await announceOtherTab()

  expect(
    await screen.findByRole('article', { name: `Issue ${NEW_TITLE} #13` }),
  ).toBeInTheDocument()
  expect(cardsWereRequestedWith([26360])).toBe(true)
})

it('refreshes when the Reading List tab regains focus without BroadcastChannel (#5862)', async () => {
  vi.stubGlobal('BroadcastChannel', undefined)
  getResponder = renamedListResponder()
  readerTitleResponder = titleSequence()
  renderBuilder()
  expect(await screen.findByLabelText(`Skip ${OLD_TITLE} series in this list`)).toBeInTheDocument()

  await act(async () => {
    window.dispatchEvent(new Event('focus'))
    await Promise.resolve()
  })

  expect(await screen.findByLabelText(`Skip ${NEW_TITLE} series in this list`)).toBeInTheDocument()
  expect(getCalls()).toHaveLength(2)
})

it('ignores a focus refresh while the tab is hidden (#5862)', async () => {
  getResponder = () => ({ data: listWithTitle(OLD_TITLE) })
  renderBuilder()
  expect(await screen.findByLabelText(`Skip ${OLD_TITLE} series in this list`)).toBeInTheDocument()

  const original = Object.getOwnPropertyDescriptor(document, 'visibilityState')
  Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => 'hidden' })
  try {
    await act(async () => {
      document.dispatchEvent(new Event('visibilitychange'))
      window.dispatchEvent(new Event('focus'))
      await Promise.resolve()
    })
    expect(getCalls()).toHaveLength(1)
  } finally {
    if (original) Object.defineProperty(document, 'visibilityState', original)
  }
})

it('keeps unsaved skip edits while reconciling the canonical title (#5862)', async () => {
  getResponder = renamedListResponder()
  readerTitleResponder = titleSequence()
  renderBuilder()
  fireEvent.click(await screen.findByLabelText(`Skip ${OLD_TITLE} series in this list`))
  expect(screen.getByLabelText(`Skip ${OLD_TITLE} series in this list`)).toBeChecked()

  await announceOtherTab()

  // The rename must not discard a local edit or silently save it.
  expect(await screen.findByLabelText(`Skip ${NEW_TITLE} series in this list`)).toBeChecked()
  expect(updateCalls()).toEqual([])
})

it('announces a committed Thread rename before this tab finishes its own refresh (#5862)', async () => {
  updateResponder = () => ({ data: { id: 10008446, title: NEW_TITLE } })
  const changes: string[] = []
  const observer = new BroadcastChannel('comic-pile-data')
  observer.addEventListener('message', (event: MessageEvent<unknown>) => {
    const data = event.data
    if (isObject(data) && 'type' in data) {
      // SAFETY: the 'in' guard above confirms the payload carries a type field.
      changes.push(String((data as { type: unknown }).type))
    }
  })
  let finishLocalRefresh: () => void = () => undefined
  const localRefresh = new Promise<void>((resolve) => {
    finishLocalRefresh = resolve
  })
  // useUpdateThread applies its cache effects to the app-wide singleton.
  const invalidateSpy = vi.spyOn(queryClient, 'invalidateQueries').mockReturnValueOnce(localRefresh)
  const wrapper = ({ children }: PropsWithChildren) => (
    <QueryClientProvider client={newClient()}>{children}</QueryClientProvider>
  )
  const { result } = renderHook(() => useUpdateThread(), { wrapper })
  let pending: Promise<unknown> = Promise.resolve()

  await act(async () => {
    pending = result.current.mutate({ id: 10008446, data: { title: NEW_TITLE } })
    await Promise.resolve()
  })
  await waitFor(() => expect(invalidateSpy).toHaveBeenCalled())

  // The other tab learns about the rename while this tab's refetch is pending.
  expect(changes).toEqual(['thread-metadata-changed'])
  await act(async () => {
    finishLocalRefresh()
    await pending
  })
  observer.close()
})

it('does not announce a Thread edit that leaves metadata unchanged (#5862)', async () => {
  updateResponder = () => ({ data: { id: 10008446, notes: 'not a rename' } })
  const changes: string[] = []
  const observer = new BroadcastChannel('comic-pile-data')
  observer.addEventListener('message', (event: MessageEvent<unknown>) => {
    const data = event.data
    if (isObject(data) && 'type' in data) {
      // SAFETY: the 'in' guard above confirms the payload carries a type field.
      changes.push(String((data as { type: unknown }).type))
    }
  })
  const { result } = renderHook(() => useUpdateThread(), {
    wrapper: ({ children }: PropsWithChildren) => (
      <QueryClientProvider client={newClient()}>{children}</QueryClientProvider>
    ),
  })

  await act(async () => {
    await result.current.mutate({ id: 10008446, data: { notes: 'not a rename' } })
  })

  expect(changes).toEqual([])
  observer.close()
})

it('ignores its own broadcast so the writing tab does not refresh twice (#5862)', async () => {
  const changes: string[] = []
  const unsubscribe = subscribeToCrossTabChanges((change) => changes.push(change.type))

  await act(async () => {
    notifyThreadMetadataChanged()
    await Promise.resolve()
  })

  expect(changes).toEqual([])
  unsubscribe()
})

it('keeps cross-tab sync best-effort when BroadcastChannel is unavailable or blocked (#5862)', () => {
  vi.stubGlobal('BroadcastChannel', undefined)
  const listener = vi.fn()
  expect(() => notifyThreadMetadataChanged()).not.toThrow()
  expect(subscribeToCrossTabChanges(listener)()).toBeUndefined()

  class BlockedBroadcastChannel {
    constructor() {
      throw new Error('BroadcastChannel blocked')
    }
  }
  vi.stubGlobal('BroadcastChannel', BlockedBroadcastChannel)
  expect(() => notifyThreadMetadataChanged()).not.toThrow()
  expect(subscribeToCrossTabChanges(listener)()).toBeUndefined()
  expect(listener).not.toHaveBeenCalled()
})

it('ignores malformed and unrelated cross-tab messages (#5862)', () => {
  const listener = vi.fn()
  const unsubscribe = subscribeToCrossTabChanges(listener)
  const otherTab = new BroadcastChannel('comic-pile-data')

  for (const data of [
    null,
    {},
    { type: 42, senderId: 'other-tab' },
    { type: 'thread-metadata-changed' },
    { type: 'unrelated-change', senderId: 'other-tab' },
  ]) {
    otherTab.postMessage(data)
  }

  expect(listener).not.toHaveBeenCalled()
  otherTab.close()
  unsubscribe()
})

it('does not refetch a Reading List for an unrelated cross-tab change (#5862)', async () => {
  getResponder = () => ({ data: listWithTitle(OLD_TITLE) })
  renderBuilder()
  await screen.findByLabelText(`Skip ${OLD_TITLE} series in this list`)

  await act(async () => {
    const otherTab = new BroadcastChannel('comic-pile-data')
    otherTab.postMessage({ type: 'reading-plans-changed', senderId: 'other-tab' })
    otherTab.close()
    await Promise.resolve()
  })

  expect(getCalls()).toHaveLength(1)
  expect(getCalls()[0]!.path).toBe('/api/v2/reading-lists/9')
})
