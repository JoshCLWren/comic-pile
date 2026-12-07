import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { UseBulkCoverRepairState } from '../pages/QueuePage/useBulkCoverRepair'
import { useBulkCoverRepair } from '../pages/QueuePage/useBulkCoverRepair'
import QueueBulkCoverRepair from '../pages/QueuePage/QueueBulkCoverRepair'

vi.mock('../pages/QueuePage/useBulkCoverRepair', () => ({
  useBulkCoverRepair: vi.fn(),
}))

const mockedUseBulkCoverRepair = vi.mocked(useBulkCoverRepair)

function state(overrides: Partial<UseBulkCoverRepairState> = {}): UseBulkCoverRepairState {
  return {
    status: 'idle',
    pass: 0,
    attempts: 0,
    repaired: 0,
    withoutCover: 0,
    failed: 0,
    remaining: 0,
    waitingForSeconds: null,
    message: null,
    isRunning: false,
    start: vi.fn(),
    cancel: vi.fn(),
    ...overrides,
  }
}

beforeEach(() => {
  mockedUseBulkCoverRepair.mockReset()
})

describe('QueueBulkCoverRepair', () => {
  it('starts an idle repair from the bulk action', async () => {
    const user = userEvent.setup()
    const start = vi.fn()
    mockedUseBulkCoverRepair.mockReturnValue(state({ start }))

    render(<QueueBulkCoverRepair />)

    expect(screen.getByTestId('queue-bulk-cover-repair')).toHaveAccessibleName(
      'Repair missing covers',
    )
    expect(screen.queryByTestId('queue-bulk-cover-status')).not.toBeInTheDocument()

    await user.click(screen.getByTestId('queue-bulk-cover-start'))
    expect(start).toHaveBeenCalledTimes(1)
  })

  it('shows pass progress and waits on a provider rate limit', () => {
    mockedUseBulkCoverRepair.mockReturnValue(
      state({
        status: 'running',
        isRunning: true,
        pass: 2,
        attempts: 4,
        repaired: 3,
        remaining: 5,
        waitingForSeconds: 9,
      }),
    )

    render(<QueueBulkCoverRepair />)

    expect(screen.getByTestId('queue-bulk-cover-status')).toHaveTextContent(
      'Waiting 9s for ComicVine. 3 repaired · 4 refresh requests.',
    )
    expect(screen.queryByTestId('queue-bulk-cover-start')).not.toBeInTheDocument()
  })

  it('cancels a running repair', async () => {
    const user = userEvent.setup()
    const cancel = vi.fn()
    mockedUseBulkCoverRepair.mockReturnValue(
      state({ status: 'running', isRunning: true, pass: 1, remaining: 2, cancel }),
    )

    render(<QueueBulkCoverRepair />)

    expect(screen.getByTestId('queue-bulk-cover-status')).toHaveTextContent(
      'Repairing covers — pass 1: 0 repaired; 2 still missing.',
    )
    await user.click(screen.getByTestId('queue-bulk-cover-cancel'))
    expect(cancel).toHaveBeenCalledTimes(1)
  })

  it('reports a stopped run and offers another attempt', () => {
    mockedUseBulkCoverRepair.mockReturnValue(
      state({
        status: 'stopped',
        attempts: 1,
        message: 'ComicVine is not configured on this server, so cover repair stopped.',
      }),
    )

    render(<QueueBulkCoverRepair />)

    expect(screen.getByTestId('queue-bulk-cover-status')).toHaveTextContent(
      'ComicVine is not configured on this server, so cover repair stopped.',
    )
    expect(screen.getByTestId('queue-bulk-cover-start')).toHaveTextContent('Repair again')
  })
})
