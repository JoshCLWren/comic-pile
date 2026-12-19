import { render } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { ThreadPool } from '../pages/RollPage/components/ThreadPool'

const baseProps = {
  pool: [],
  selectedThreadId: null,
  snoozedThreads: [],
  snoozedExpanded: false,
  onThreadClick: vi.fn(),
  onUnsnooze: vi.fn(),
  onToggleSnoozed: vi.fn(),
  onShuffle: vi.fn(),
  unsnoozeIsPending: false,
  shuffleIsPending: false,
}

afterEach(() => {
  vi.restoreAllMocks()
})

describe('ThreadPool roll return position (#7247)', () => {
  it('does not request a page-top scroll when leaving the rating view', () => {
    // #7247: the board returning from the rating workspace is anchored by
    // `useRollViewport`, which scrolls the die into view. ThreadPool must
    // not also request the page top, so the return has one anchor.
    const scrollTo = vi.spyOn(window, 'scrollTo').mockImplementation(() => undefined)
    const { rerender } = render(
      <MemoryRouter>
        <ThreadPool {...baseProps} isRatingView />
      </MemoryRouter>,
    )

    expect(scrollTo).not.toHaveBeenCalled()

    rerender(
      <MemoryRouter>
        <ThreadPool {...baseProps} isRatingView={false} />
      </MemoryRouter>,
    )

    expect(scrollTo).not.toHaveBeenCalled()
  })

  it('does not reset scroll during ordinary roll-pool rerenders', () => {
    const scrollTo = vi.spyOn(window, 'scrollTo').mockImplementation(() => undefined)
    const { rerender } = render(
      <MemoryRouter>
        <ThreadPool {...baseProps} isRatingView={false} />
      </MemoryRouter>,
    )

    rerender(
      <MemoryRouter>
        <ThreadPool {...baseProps} isRatingView={false} snoozedExpanded />
      </MemoryRouter>,
    )

    expect(scrollTo).not.toHaveBeenCalled()
  })
})
