import { fireEvent, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createMockThread, renderCard } from './queueThreadCardTestUtils'

const responsive = { isMobile: true, isTablet: false, isDesktop: false }

vi.mock('../utils/responsive', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../utils/responsive')>()
  return {
    ...actual,
    useResponsive: () => responsive,
  }
})

vi.mock('../pages/QueuePage/QueueNextIssueCard', () => ({
  default: ({ threadId, seriesNavigation }: { threadId: number; seriesNavigation?: boolean }) => (
    <div data-testid="mock-queue-next-issue">
      Exact issue lookup for {threadId}
      {seriesNavigation ? ' with series navigation' : ''}
    </div>
  ),
}))

vi.mock('../components/MarqueeTitle', () => ({
  MarqueeTitle: ({ title }: { title: string }) => <span>{title}</span>,
}))

vi.mock('../components/PositionMenu', () => ({
  default: () => <div data-testid="mock-position-menu" />,
}))

describe('QueueThreadCard phone issue sheet (#6643)', () => {
  beforeEach(() => {
    responsive.isMobile = true
    responsive.isTablet = false
    responsive.isDesktop = false
    vi.spyOn(window.history, 'pushState')
    vi.spyOn(window.history, 'back').mockImplementation(() => {})
  })

  afterEach(() => {
    vi.restoreAllMocks()
  })

  it('opens the shared exact-issue detail in a sheet on phones, not inline', async () => {
    const user = userEvent.setup()
    renderCard(createMockThread({ id: 7, title: 'Alpha Flight' }))

    await user.click(screen.getByRole('button', { name: 'Read & Rate' }))

    const sheet = screen.getByTestId('queue-issue-sheet')
    expect(sheet).toBeInTheDocument()
    expect(screen.getByTestId('mock-queue-next-issue')).toHaveTextContent('Exact issue lookup for 7 with series navigation')
    expect(screen.queryByRole('region', { name: /Exact issue actions/ })).not.toBeInTheDocument()
    expect(window.history.pushState).toHaveBeenCalledTimes(1)
  })

  it('closes with the Close control, popping its history entry and restoring the row control', async () => {
    const user = userEvent.setup()
    renderCard(createMockThread())
    const opener = screen.getByRole('button', { name: 'Read & Rate' })
    await user.click(opener)

    await user.click(screen.getByRole('button', { name: 'Close modal' }))

    expect(screen.queryByTestId('queue-issue-sheet')).not.toBeInTheDocument()
    expect(window.history.back).toHaveBeenCalledTimes(1)
    expect(opener).toHaveFocus()
  })

  it('closes on browser Back without leaving the Queue surface', async () => {
    const user = userEvent.setup()
    renderCard(createMockThread())
    await user.click(screen.getByRole('button', { name: 'Read & Rate' }))
    expect(screen.getByTestId('queue-issue-sheet')).toBeInTheDocument()

    // Browser Back pops the pushed same-URL entry: the URL is unchanged and
    // the marker disappears from history state before popstate fires.
    window.history.replaceState({}, '')
    fireEvent.popState(window)

    expect(screen.queryByTestId('queue-issue-sheet')).not.toBeInTheDocument()
    expect(window.history.back).not.toHaveBeenCalled()
  })

  it('opens the same exact-issue detail as a right-side drawer on desktop', async () => {
    responsive.isMobile = false
    responsive.isDesktop = true
    const user = userEvent.setup()
    renderCard(createMockThread())
    const opener = screen.getByRole('button', { name: 'Read & Rate' })

    await user.click(opener)

    const drawer = screen.getByTestId('queue-issue-sheet')
    expect(drawer).toHaveAttribute('role', 'dialog')
    expect(screen.getByTestId('mock-queue-next-issue')).toHaveTextContent('Exact issue lookup for 1')
    expect(screen.queryByRole('region', { name: /Exact issue actions/ })).not.toBeInTheDocument()
    expect(window.history.pushState).not.toHaveBeenCalled()

    await user.click(screen.getByRole('button', { name: 'Close modal' }))

    expect(screen.queryByTestId('queue-issue-sheet')).not.toBeInTheDocument()
    expect(opener).toHaveFocus()
  })
})
