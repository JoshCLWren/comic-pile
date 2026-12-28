import { act, fireEvent, renderHook, screen } from '../test/renderWithQueryClient'
import { ToastProvider } from '../contexts/ToastProvider'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useRollPoolRefresh } from '../pages/RollPage/useRollPoolRefresh'
import { queryClient } from '../query/queryClient'

function renderPoolRefresh(snoozeMutation: {
  mutate?: () => unknown
  retryRefresh: () => Promise<boolean>
}) {
  return renderHook(() => useRollPoolRefresh({ queryClient, snoozeMutation }), {
    wrapper: ToastProvider,
  })
}

describe('useRollPoolRefresh', () => {
  beforeEach(() => {
    queryClient.clear()
  })

  afterEach(() => {
    vi.restoreAllMocks()
  })

  it('offers a retry on a failed snooze refresh, and the retry never repeats the snooze', async () => {
    const mutate = vi.fn()
    const retryRefresh = vi.fn().mockResolvedValue(true)
    const snoozeMutation = { mutate, retryRefresh }
    const { result } = renderPoolRefresh(snoozeMutation)

    const error = new Error('pool unavailable')

    act(() => {
      result.current.reportSnoozeRefreshFailed(error)
    })

    // A failed refresh after a snooze surfaces a refresh-only retry toast.
    const retryButton = screen.getByRole('button', { name: 'Retry refresh' })
    expect(retryButton).toBeInTheDocument()

    // Clicking retry re-scopes the pool via retryRefresh and never re-snoozes.
    await act(async () => {
      fireEvent.click(retryButton)
    })

    expect(retryRefresh).toHaveBeenCalledTimes(1)
    expect(mutate).not.toHaveBeenCalled()
  })
})
