import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import userEvent from '@testing-library/user-event'
import { cleanup, fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import ReadingListOrderCorrection from '../components/ReadingListOrderCorrection'
import type { CustomCBL, CustomCBLEntry, CustomCBLWrite } from '../services/api-custom-cbl'

import axios from 'axios'
import api from '../services/api'
import { installNetworkLedger, type LedgerResponse, type NetworkLedger } from '../test/network-budget/requestLedger'

const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let cards: Array<{ issue_id: number; provider_issue_number: string }>
let writes: CustomCBLWrite[]
let reply: LedgerResponse

function entry(
  id: number,
  issueId: number,
  issueNumber: string,
  position: number,
): CustomCBLEntry {
  return {
    id,
    position,
    issue_id: issueId,
    thread_id: 3,
    series_name: 'Synthetic Series',
    issue_number: issueNumber,
    status: 'unread',
    is_checkpoint: false,
      // SAFETY: Type assertion is safe for test data
      checkpoint_target_issue_ids: [] as number[],
    gate: 'none',
    skipped: false,
  }
}

function conflictingList(overrides: Partial<CustomCBL> = {}): CustomCBL {
  return {
    id: 12,
    user_id: 1,
    name: 'Synthetic List',
    description: null,
    mode: 'strict',
    issue_count: 2,
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-01T00:00:00Z',
    entries: [entry(1, 10, '109', 0), entry(2, 11, '105', 1)],
    ...overrides,
  }
}

function renderCorrection(list: CustomCBL = conflictingList()) {
  const client = new QueryClient({
    defaultOptions: {
      queries: { retry: false },
      mutations: { retry: false },
    },
  })
  const onCorrected = vi.fn()
  const view = render(
    <QueryClientProvider client={client}>
      <ReadingListOrderCorrection list={list} onCorrected={onCorrected} />
    </QueryClientProvider>,
  )
  return { ...view, client, onCorrected }
}

function cycleError() {
  return {
    status: 422,
    data: {
      detail: {
        code: 'reading_list_cycle',
        message: 'Cycle detected',
        path: [
          {
            source_issue_id: 10,
            source_issue_name: 'Synthetic Series #109',
            source_thread_id: 3,
            target_issue_id: 11,
            target_issue_name: 'Synthetic Series #105',
            target_thread_id: 3,
            origin: 'list',
            prerequisite_origin: null,
            provenance: [],
          },
        ],
      },
    },
  }
}

describe('#6157 Reading List authored-order correction', () => {
  beforeEach(() => {
    cards = []
    writes = []
    reply = { status: 500, data: { detail: 'Unexpected write' } }
    ledger = installNetworkLedger(api, { handlers: {
      'GET /api/v2/auth/csrf': () => ({ data: { csrf_token: 'test-token' } }),
      'POST /api/v2/issues/cards': () => ({ data: { items: cards } }),
      'PUT /api/v2/reading-lists/12': () => reply,
    } })
    const transport = axios.getAdapter(api.defaults.adapter)
    api.defaults.adapter = config => {
      if (config.method === 'put') writes.push(JSON.parse(String(config.data)))
      return transport(config)
    }
  })

  afterEach(() => {
    cleanup()
    api.defaults.adapter = originalAdapter
    expect(ledger.unhandled()).toEqual([])
  })

  it('renders nothing and never writes when the authored order agrees with numbering', () => {
    const { container } = renderCorrection(
      conflictingList({ entries: [entry(1, 10, '105', 0), entry(2, 11, '109', 1)] }),
    )

    expect(container).toBeEmptyDOMElement()
    expect(writes).toHaveLength(0)
  })

  it('reports the same provider-numbering conflict the reader explains', async () => {
    cards = [
      { issue_id: 10, provider_issue_number: '109' },
      { issue_id: 11, provider_issue_number: '105' },
    ]

    renderCorrection(
      conflictingList({ entries: [entry(1, 10, '1', 0), entry(2, 11, '2', 1)] }),
    )

    expect(await screen.findByText('This list places #109 before #105.')).toBeVisible()
    expect(screen.getByTestId('apply-reviewed-correction')).toBeEnabled()
  })

  it('shows the explained conflict and both choices without changing the saved order on open', () => {
    renderCorrection()

    expect(screen.getByTestId('reading-list-order-correction')).toBeVisible()
    expect(screen.getByText('This list places #109 before #105.')).toBeVisible()
    expect(screen.getByRole('button', { name: 'Keep authored order' })).toBeVisible()
    expect(screen.getByRole('button', { name: 'Apply reviewed correction' })).toBeVisible()
    expect(screen.queryByText('Pending change preview')).not.toBeInTheDocument()
    expect(writes).toHaveLength(0)
  })

  it('previews the proposed order and saves only after explicit confirmation', async () => {
    const user = userEvent.setup()
    const saved = conflictingList({
      updated_at: '2026-12-01T00:05:00Z',
      entries: [entry(2, 11, '105', 0), entry(1, 10, '109', 1)],
    })
    reply = { data: saved }
    const { onCorrected } = renderCorrection()

    await user.click(screen.getByTestId('apply-reviewed-correction'))

    expect(screen.getByText('Pending change preview')).toBeVisible()
    expect(
      screen.getByText(
        'First unread before save: Synthetic Series #109. After save: Synthetic Series #105.',
      ),
    ).toBeVisible()
    expect(screen.getByText('Position: #2 → #1')).toBeVisible()
    expect(screen.getByText('Position: #1 → #2')).toBeVisible()
    expect(writes).toHaveLength(0)

    await user.click(screen.getByTestId('confirm-order-correction'))

    await waitFor(() => expect(writes).toHaveLength(1))
    const [payload] = writes
    expect(ledger.summary()['PUT /api/v2/reading-lists/12']).toBe(1)
    expect(payload.issue_ids).toEqual([11, 10])
    expect(payload.expected_updated_at).toBe('2026-12-01T00:00:00Z')
    expect(payload.entry_intents).toEqual({
      10: { gate: 'none', skipped: false },
      11: { gate: 'none', skipped: false },
    })
    await waitFor(() => expect(onCorrected).toHaveBeenCalledWith(saved))
  })

  it('surfaces a rejected cycle and leaves the saved order unchanged', async () => {
    const user = userEvent.setup()
    reply = cycleError()
    const { onCorrected } = renderCorrection()

    await user.click(screen.getByTestId('apply-reviewed-correction'))
    await user.click(screen.getByTestId('confirm-order-correction'))

    const alert = await screen.findByTestId('order-correction-cycle-error')
    expect(alert).toHaveTextContent('This order would create a reading cycle')
    expect(alert).toHaveTextContent('Synthetic Series #109 → Synthetic Series #105')
    expect(alert).toHaveTextContent('Nothing was saved.')
    expect(onCorrected).not.toHaveBeenCalled()
    expect(screen.getByText('This list places #109 before #105.')).toBeVisible()
    expect(writes).toHaveLength(1)
  })

  it('keeps the authored order without writing when the reader chooses it', async () => {
    const user = userEvent.setup()
    renderCorrection()

    const keep = screen.getByTestId('keep-authored-order')
    keep.focus()
    await user.keyboard('{Enter}')

    expect(screen.getByRole('status')).toHaveTextContent(
      'Keeping the authored order. Nothing was changed.',
    )
    expect(screen.queryByText('Pending change preview')).not.toBeInTheDocument()
    expect(writes).toHaveLength(0)
  })

  it('keeps both actions reachable at 390px and exposes a keyboard focus ring', async () => {
    Object.defineProperty(window, 'innerWidth', { configurable: true, value: 390 })
    fireEvent(window, new Event('resize'))
    const user = userEvent.setup()
    renderCorrection()

    const keep = screen.getByTestId('keep-authored-order')
    const apply = screen.getByTestId('apply-reviewed-correction')
    expect(keep).toBeVisible()
    expect(apply).toBeVisible()
    expect(keep).toHaveClass('min-h-11')
    expect(apply).toHaveClass('min-h-11', 'focus-visible:outline-[var(--theme-focus-ring)]')

    apply.focus()
    await user.keyboard('{Enter}')
    expect(screen.getByText('Pending change preview')).toBeVisible()
  })
})
