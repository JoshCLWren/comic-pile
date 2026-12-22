import { act } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import StopReadingDialog from '../components/StopReadingDialog'
import StopReadingSeriesAction from '../components/StopReadingSeriesAction'
import { queryKeys } from '../query/queryKeys'
import { threadsApi } from '../services/api-threads'

function renderDialog(overrides: Partial<Parameters<typeof StopReadingDialog>[0]> = {}) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  client.setQueryData(queryKeys.queue.activeCount(), 3)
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
    client,
  }
}

let stopReadingSeries: ReturnType<typeof vi.spyOn>

beforeEach(() => {
  stopReadingSeries = vi.spyOn(threadsApi, 'stopReadingSeries').mockResolvedValue({
    thread_id: 7,
    scope: 'auto',
    collection_exclusion_id: 11,
    already_stopped: false,
    affected_thread_ids: [7],
    excluded_thread_ids: [7],
    abandoned_issue_ids: [13, 14, 15],
    affected_list_ids: [],
    newly_skipped_entry_count: 0,
    bypassed_prerequisite_ids: [],
  })
})

afterEach(() => {
  vi.restoreAllMocks()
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
    const { props, client } = renderDialog()

    await user.click(await screen.findByRole('button', { name: 'Stop reading “Ultimate Black Panther”' }))

    await waitFor(() => expect(stopReadingSeries).toHaveBeenCalledWith({ thread_id: 7 }))
    await waitFor(() =>
      expect(props.onStopped).toHaveBeenCalledWith({
        affectedThreadIds: [7],
        abandonedIssueIds: [13, 14, 15],
      }),
    )
    expect(stopReadingSeries).toHaveBeenCalledTimes(1)
    expect(client.getQueryState(queryKeys.queue.activeCount())?.isInvalidated).toBe(true)
  })

  it('shows a pending state and refuses a second submit while stopping', async () => {
    let resolveStop!: (value: Awaited<ReturnType<typeof threadsApi.stopReadingSeries>>) => void
    stopReadingSeries.mockImplementationOnce(() => new Promise((resolve) => { resolveStop = resolve }))
    const { props } = renderDialog()
    const confirm = screen.getByRole('button', { name: 'Stop reading “Ultimate Black Panther”' })

    act(() => {
      confirm.click()
      confirm.click()
    })

    await waitFor(() => expect(stopReadingSeries).toHaveBeenCalledTimes(1))
    expect(await screen.findByRole('button', { name: 'Stopping…' })).toBeDisabled()
    expect(screen.getByRole('button', { name: 'Cancel' })).toBeDisabled()
    expect(props.onStopped).not.toHaveBeenCalled()

    await act(async () => {
      resolveStop({
        thread_id: 7,
        scope: 'auto',
        collection_exclusion_id: 11,
        already_stopped: false,
        affected_thread_ids: [7],
        excluded_thread_ids: [7],
        abandoned_issue_ids: [13, 14, 15],
        affected_list_ids: [],
        newly_skipped_entry_count: 0,
        bypassed_prerequisite_ids: [],
      })
    })

    await waitFor(() => expect(props.onStopped).toHaveBeenCalledTimes(1))
    expect(stopReadingSeries).toHaveBeenCalledTimes(1)
  })

  it('closes without calling the API on cancel', async () => {
    const { props } = renderDialog()
    const user = userEvent.setup()

    await user.click(screen.getByRole('button', { name: 'Cancel' }))

    expect(props.onClose).toHaveBeenCalledTimes(1)
    expect(stopReadingSeries).not.toHaveBeenCalled()
  })

  it('stays open and shows the error when the stop fails', async () => {
    stopReadingSeries.mockRejectedValueOnce(new Error('stop failed'))
    const user = userEvent.setup()
    renderDialog()

    await user.click(await screen.findByRole('button', { name: 'Stop reading “Ultimate Black Panther”' }))

    await waitFor(() =>
      expect(screen.getByRole('alert')).toHaveTextContent('stop failed'),
    )
    expect(screen.getByRole('dialog', { name: 'Stop reading this series' })).toBeInTheDocument()
    expect(stopReadingSeries).toHaveBeenCalledTimes(1)
  })
})

describe('StopReadingSeriesAction', () => {
  function renderTrigger() {
    const client = new QueryClient({
      defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
    })
    return render(
      <QueryClientProvider client={client}>
        <StopReadingSeriesAction
          threadId={7}
          seriesTitle="Ultimate Black Panther"
          className="min-h-11"
        />
      </QueryClientProvider>,
    )
  }

  it('opens the one shared confirmation from a surface trigger', async () => {
    const user = userEvent.setup()
    renderTrigger()

    await user.click(screen.getByRole('button', { name: 'Stop reading Ultimate Black Panther' }))

    expect(screen.getByRole('dialog', { name: 'Stop reading this series' })).toBeInTheDocument()
    expect(stopReadingSeries).not.toHaveBeenCalled()
  })

  it('closes the confirmation after a successful stop', async () => {
    const user = userEvent.setup()
    renderTrigger()

    await user.click(screen.getByRole('button', { name: 'Stop reading Ultimate Black Panther' }))
    await user.click(screen.getByRole('button', { name: 'Stop reading “Ultimate Black Panther”' }))

    await waitFor(() =>
      expect(screen.queryByRole('dialog', { name: 'Stop reading this series' })).not.toBeInTheDocument(),
    )
    expect(stopReadingSeries).toHaveBeenCalledTimes(1)
  })
})
