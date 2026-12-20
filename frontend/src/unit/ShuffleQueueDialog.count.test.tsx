import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import { expect, it, vi } from 'vitest'
import { useActiveSeriesCount } from '../hooks/useQueue'
import ShuffleQueueDialog from '../pages/QueuePage/ShuffleQueueDialog'
import { queryKeys } from '../query/queryKeys'
import type { threadsApi } from '../services/api-threads'

function renderConfirmation(list: typeof threadsApi.list) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const confirm = vi.fn()
  const cancel = vi.fn()
  function Confirmation() {
    const count = useActiveSeriesCount(true, { list })
    return (
      <ShuffleQueueDialog
        isOpen
        seriesCount={count}
        isPending={false}
        onConfirm={confirm}
        onCancel={cancel}
      />
    )
  }
  render(<QueryClientProvider client={client}><Confirmation /></QueryClientProvider>)
  return { client, confirm, cancel, dialog: screen.getByTestId('shuffle-queue-dialog') }
}

it.each([0, 82])('does not invent a count before the actual total of %i arrives', async (count) => {
  const list = vi.fn<typeof threadsApi.list>().mockResolvedValue({
    threads: [], next_page_token: null, active_count: count,
  })
  const { dialog, confirm } = renderConfirmation(list)
  expect(dialog).toHaveTextContent('every active series')
  expect(dialog).not.toHaveTextContent('all 0 series')
  await waitFor(() => expect(dialog).toHaveTextContent(`all ${count} series`))
  expect(list).toHaveBeenCalledTimes(1)
  expect(confirm).not.toHaveBeenCalled()
})

it('keeps the whole-queue warning on count failure and cancels without shuffling', async () => {
  const list = vi.fn<typeof threadsApi.list>().mockRejectedValue(new Error('count unavailable'))
  const { client, dialog, confirm, cancel } = renderConfirmation(list)
  await waitFor(() => expect(client.getQueryState(queryKeys.queue.activeCount())?.status).toBe('error'))
  expect(dialog).toHaveTextContent('every active series')
  expect(dialog).not.toHaveTextContent('all 0 series')
  expect(dialog).toHaveTextContent('This cannot be undone.')
  fireEvent.click(screen.getByRole('button', { name: 'Cancel' }))
  expect(cancel).toHaveBeenCalledTimes(1)
  expect(confirm).not.toHaveBeenCalled()
  expect(list).toHaveBeenCalledTimes(1)
})
