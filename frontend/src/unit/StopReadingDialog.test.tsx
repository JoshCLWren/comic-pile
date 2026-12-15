import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import StopReadingDialog from '../components/StopReadingDialog'

const mocks = vi.hoisted(() => ({
  stopReadingSeries: vi.fn(),
  invalidateAfterQueueMutation: vi.fn(),
}))

vi.mock('../services/api-threads', () => ({
  threadsApi: {
    stopReadingSeries: mocks.stopReadingSeries,
  },
}))

vi.mock('../query/cacheEffects', () => ({
  invalidateAfterQueueMutation: (...args: unknown[]) => mocks.invalidateAfterQueueMutation(...args),
}))

function renderDialog(overrides: Partial<Parameters<typeof StopReadingDialog>[0]> = {}) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  const props = {
    isOpen: true,
    threadId: 7,
    seriesTitle: 'Ultimate Black Panther',
    onClose: vi.fn(),
    onStopped: vi.fn(),
    ...overrides,
  }
  return {
    ...render(
      <QueryClientProvider client={client}>
        <StopReadingDialog {...props} />
      </QueryClientProvider>,
    ),
    props,
  }
}

beforeEach(() => {
  vi.clearAllMocks()
  mocks.stopReadingSeries.mockResolvedValue({
    affected_thread_ids: [7],
    abandoned_issue_ids: [13, 14, 15],
  })
  mocks.invalidateAfterQueueMutation.mockResolvedValue(undefined)
})

describe('StopReadingDialog', () => {
  it('names the series and explains what stopping does', () => {
    renderDialog()

    expect(screen.getByRole('dialog', { name: 'Stop reading this series' })).toBeInTheDocument()
    expect(
      screen.getByRole('button', { name: 'Stop reading “Ultimate Black Panther”' }),
    ).toBeInTheDocument()
    expect(screen.getByText(/drop .*unread issues from your personal reading order/)).toBeInTheDocument()
    expect(screen.getByText(/other lists, reading history and ratings are kept/)).toBeInTheDocument()
  })

  it('submits exactly once through the stop API and reports the affected scope', async () => {
    const user = userEvent.setup()
    const { props } = renderDialog()

    await user.click(await screen.findByRole('button', { name: 'Stop reading “Ultimate Black Panther”' }))

    await waitFor(() => expect(mocks.stopReadingSeries).toHaveBeenCalledWith({ thread_id: 7 }))
    await waitFor(() =>
      expect(props.onStopped).toHaveBeenCalledWith({
        affectedThreadIds: [7],
        abandonedIssueIds: [13, 14, 15],
      }),
    )
    expect(mocks.stopReadingSeries).toHaveBeenCalledTimes(1)
    expect(mocks.invalidateAfterQueueMutation).toHaveBeenCalled()
  })

  it('closes without calling the API on cancel', async () => {
    const { props } = renderDialog()
    const user = userEvent.setup()

    await user.click(screen.getByRole('button', { name: 'Cancel' }))

    expect(props.onClose).toHaveBeenCalledTimes(1)
    expect(mocks.stopReadingSeries).not.toHaveBeenCalled()
  })

  it('stays open and shows the error when the stop fails', async () => {
    mocks.stopReadingSeries.mockRejectedValueOnce(new Error('stop failed'))
    const user = userEvent.setup()
    renderDialog()

    await user.click(await screen.findByRole('button', { name: 'Stop reading “Ultimate Black Panther”' }))

    await waitFor(() =>
      expect(screen.getByRole('alert')).toHaveTextContent('stop failed'),
    )
    expect(screen.getByRole('dialog', { name: 'Stop reading this series' })).toBeInTheDocument()
    expect(mocks.stopReadingSeries).toHaveBeenCalledTimes(1)
  })
})
