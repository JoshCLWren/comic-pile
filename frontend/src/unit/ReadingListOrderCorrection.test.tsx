import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import userEvent from '@testing-library/user-event'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import ReadingListOrderCorrection from '../components/ReadingListOrderCorrection'
import type { CustomCBL, CustomCBLEntry } from '../services/api-custom-cbl'

const mocks = vi.hoisted(() => {
  const cards: Array<{
    issue_id: number
    provider_issue_number?: string | null
    issue_number_alias?: string | null
  }> = []
  return {
    update: vi.fn(),
    cards,
  }
})

vi.mock('../hooks/useIssueCards', () => {
  const indexIssueCards = (cards: Array<{ issue_id: number }> | undefined) =>
    new Map((cards ?? []).map((card) => [card.issue_id, card]))
  return {
    useIssueCards: () => ({ data: mocks.cards, isPending: false, isError: false }),
    indexIssueCards,
  }
})

vi.mock('../services/api-custom-cbl', async () => {
  const actual = await vi.importActual<typeof import('../services/api-custom-cbl')>(
    '../services/api-custom-cbl',
  )
  return {
    ...actual,
    customCBLApi: { ...actual.customCBLApi, update: mocks.update },
  }
})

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
    isAxiosError: true,
    response: {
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
    },
  }
}

function confirmationRequiredError() {
  return {
    isAxiosError: true,
    response: {
      status: 422,
      data: {
        detail: {
          code: 'reading_list_predecessor_confirmation_required',
          message: 'Confirm the changed waits',
          predecessor_changes: [
            {
              issue_id: 10,
              issue_name: 'Synthetic Series #109',
              before_issue_ids: [],
              before_issue_names: [],
              after_issue_ids: [11],
              after_issue_names: ['Synthetic Series #105'],
            },
          ],
        },
      },
    },
  }
}

describe('#6157 Reading List authored-order correction', () => {
  beforeEach(() => {
    mocks.update.mockReset()
    mocks.cards = []
  })

  it('renders nothing and never writes when the authored order agrees with numbering', () => {
    const { container } = renderCorrection(
      conflictingList({ entries: [entry(1, 10, '105', 0), entry(2, 11, '109', 1)] }),
    )

    expect(container).toBeEmptyDOMElement()
    expect(mocks.update).not.toHaveBeenCalled()
  })

  it('reports the same provider-numbering conflict the reader explains', () => {
    mocks.cards = [
      { issue_id: 10, provider_issue_number: '109' },
      { issue_id: 11, provider_issue_number: '105' },
    ]

    renderCorrection(
      conflictingList({ entries: [entry(1, 10, '1', 0), entry(2, 11, '2', 1)] }),
    )

    expect(screen.getByText('This list places #109 before #105.')).toBeVisible()
    expect(screen.getByTestId('apply-reviewed-correction')).toBeEnabled()
  })

  it('shows the explained conflict and both choices without changing the saved order on open', () => {
    renderCorrection()

    expect(screen.getByTestId('reading-list-order-correction')).toBeVisible()
    expect(screen.getByText('This list places #109 before #105.')).toBeVisible()
    expect(screen.getByRole('button', { name: 'Keep authored order' })).toBeVisible()
    expect(screen.getByRole('button', { name: 'Apply reviewed correction' })).toBeVisible()
    expect(screen.queryByText('Pending change preview')).not.toBeInTheDocument()
    expect(mocks.update).not.toHaveBeenCalled()
  })

  it('previews the proposed order and saves only after explicit confirmation', async () => {
    const user = userEvent.setup()
    const saved = conflictingList({
      updated_at: '2026-12-01T00:05:00Z',
      entries: [entry(2, 11, '105', 0), entry(1, 10, '109', 1)],
    })
    mocks.update.mockResolvedValue(saved)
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
    expect(mocks.update).not.toHaveBeenCalled()

    await user.click(screen.getByTestId('confirm-order-correction'))

    await waitFor(() => expect(mocks.update).toHaveBeenCalledTimes(1))
    const [listId, payload] = mocks.update.mock.calls[0]
    expect(listId).toBe(12)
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
    mocks.update.mockRejectedValue(cycleError())
    const { onCorrected } = renderCorrection()

    await user.click(screen.getByTestId('apply-reviewed-correction'))
    await user.click(screen.getByTestId('confirm-order-correction'))

    const alert = await screen.findByTestId('order-correction-cycle-error')
    expect(alert).toHaveTextContent('This order would create a reading cycle')
    expect(alert).toHaveTextContent('Synthetic Series #109 → Synthetic Series #105')
    expect(alert).toHaveTextContent('Nothing was saved.')
    expect(onCorrected).not.toHaveBeenCalled()
    expect(screen.getByText('This list places #109 before #105.')).toBeVisible()
    expect(mocks.update).toHaveBeenCalledTimes(1)
  })

  it('reviews changed waits before saving and can cancel the confirmation', async () => {
    const user = userEvent.setup()
    const saved = conflictingList({
      updated_at: '2026-12-01T00:05:00Z',
      entries: [entry(2, 11, '105', 0), entry(1, 10, '109', 1)],
    })
    mocks.update
      .mockRejectedValueOnce(confirmationRequiredError())
      .mockRejectedValueOnce(confirmationRequiredError())
      .mockResolvedValueOnce(saved)
    const { onCorrected } = renderCorrection()

    await user.click(screen.getByTestId('apply-reviewed-correction'))
    await user.click(screen.getByTestId('confirm-order-correction'))

    const firstDialog = await screen.findByRole('dialog', { name: 'Confirm waiting changes' })
    expect(
      within(firstDialog).getByText(
        'Synthetic Series #109 now waits on Synthetic Series #105.',
      ),
    ).toBeVisible()
    await user.click(within(firstDialog).getByRole('button', { name: 'Cancel' }))
    await waitFor(() =>
      expect(screen.queryByRole('dialog', { name: 'Confirm waiting changes' })).not.toBeInTheDocument(),
    )
    expect(mocks.update).toHaveBeenCalledTimes(1)
    expect(onCorrected).not.toHaveBeenCalled()

    await user.click(screen.getByTestId('confirm-order-correction'))
    const secondDialog = await screen.findByRole('dialog', { name: 'Confirm waiting changes' })
    await user.click(within(secondDialog).getByRole('button', { name: 'Confirm and save' }))

    await waitFor(() => expect(mocks.update).toHaveBeenCalledTimes(3))
    const [, confirmedPayload] = mocks.update.mock.calls[2]
    expect(confirmedPayload.confirmed_predecessor_changes).toEqual(
      confirmationRequiredError().response.data.detail.predecessor_changes,
    )
    await waitFor(() => expect(onCorrected).toHaveBeenCalledWith(saved))
  })

  it('surfaces a stale write and asks the reader to refresh instead of retrying blindly', async () => {
    const user = userEvent.setup()
    mocks.update.mockRejectedValueOnce({
      isAxiosError: true,
      response: {
        status: 409,
        data: {
          detail: {
            code: 'reading_list_stale_write',
            message: 'This Reading List changed since you loaded it.',
          },
        },
      },
    })
    renderCorrection()

    await user.click(screen.getByTestId('apply-reviewed-correction'))
    await user.click(screen.getByTestId('confirm-order-correction'))

    expect(await screen.findByRole('alert')).toHaveTextContent(
      'This Reading List changed since you loaded it.',
    )
  })

  it('surfaces an unexpected save failure with its message', async () => {
    const user = userEvent.setup()
    mocks.update.mockRejectedValueOnce({
      isAxiosError: true,
      response: { status: 500, data: { detail: { message: 'Server exploded' } } },
    })
    renderCorrection()

    await user.click(screen.getByTestId('apply-reviewed-correction'))
    await user.click(screen.getByTestId('confirm-order-correction'))

    expect(await screen.findByRole('alert')).toHaveTextContent('Server exploded')
  })

  it('summarizes more than four numbering conflicts', () => {
    renderCorrection(
      conflictingList({
        entries: [109, 105, 103, 101, 99, 97].map((number, index) =>
          entry(index + 1, index + 10, String(number), index),
        ),
      }),
    )

    expect(screen.getByText(/more numbering differences in this list/)).toBeVisible()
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
    expect(mocks.update).not.toHaveBeenCalled()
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
