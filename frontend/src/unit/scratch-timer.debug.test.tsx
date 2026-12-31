import { render } from '../test/renderWithQueryClient'
import { describe, expect, it, vi } from 'vitest'
import { QueueTagFilterControl } from '../pages/QueuePage/QueueTagFilterControl'
import Modal from '../components/Modal'
import { useTags } from '../hooks/useTags'
import { queryClient } from '../query/queryClient'

function Probe() {
  useTags(undefined, false)
  return null
}

describe('timer debug', () => {
  it('control mount/unmount', () => {
    vi.useFakeTimers()
    const before = vi.getTimerCount()
    const { unmount } = render(
      <QueueTagFilterControl tagIds={[]} onToggleTag={() => undefined} onClearTags={() => undefined} />,
    )
    const mounted = vi.getTimerCount()
    unmount()
    const after = vi.getTimerCount()
    vi.useRealTimers()
    expect({ before, mounted, after }).toEqual({ before: 0, mounted: 0, after: 0 })
  })

  it('closed modal mount/unmount', () => {
    vi.useFakeTimers()
    const { unmount } = render(
      <Modal isOpen={false} title="t" onClose={() => undefined}>
        x
      </Modal>,
    )
    const mounted = vi.getTimerCount()
    unmount()
    const after = vi.getTimerCount()
    vi.useRealTimers()
    expect({ mounted, after }).toEqual({ mounted: 0, after: 0 })
  })

  it('useTags disabled mount/unmount', () => {
    vi.useFakeTimers()
    const { unmount } = render(<Probe />)
    const mounted = vi.getTimerCount()
    unmount()
    const after = vi.getTimerCount()
    queryClient.clear()
    const afterClear = vi.getTimerCount()
    vi.useRealTimers()
    expect({ mounted, after, afterClear }).toEqual({ mounted: 0, after: 1, afterClear: 0 })
  })
})
