import { act, fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { QueueControls } from '../pages/QueuePage/QueueControls'
import type { QueueSortBy } from '../pages/QueuePage/useQueueFilters'

const baseProps = {
  activeCount: 3,
  resultCountText: '3 of 3 series',
  shuffleDisabled: false,
  shufflePending: false,
  onShuffle: vi.fn(),
  onAddSeries: vi.fn(),
  onBulkMapSeries: vi.fn(),
  // SAFETY: test fixture uses the valid default sort option
  sortBy: 'position' as QueueSortBy,
  onSortChange: vi.fn(),
  browseFilter: 'all' as const,
  onBrowseFilterChange: vi.fn(),
  searchQuery: '',
  onSearchChange: vi.fn(),
}

/** Mirrors SEARCH_DEBOUNCE_MS in QueueControls.tsx, which is not exported (#7152). */
const SEARCH_DEBOUNCE_MS = 400

const flushDebounce = async () => {
  await waitFor(() => {
    expect(baseProps.onSearchChange).toHaveBeenCalled()
  })
}

describe('QueueControls', () => {
  beforeEach(() => {
    baseProps.onShuffle.mockClear()
    baseProps.onAddSeries.mockClear()
    baseProps.onBulkMapSeries.mockClear()
    baseProps.onSortChange.mockClear()
    baseProps.onBrowseFilterChange.mockClear()
    baseProps.onSearchChange.mockClear()
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  it('debounces search input and only commits after the delay', async () => {
    const user = userEvent.setup()
    render(<QueueControls {...baseProps} />)
    const input = screen.getByPlaceholderText('Search...')

    await user.type(input, 'batman')
    expect(baseProps.onSearchChange).not.toHaveBeenCalled()

    await flushDebounce()
    expect(baseProps.onSearchChange).toHaveBeenCalledTimes(1)
    expect(baseProps.onSearchChange).toHaveBeenLastCalledWith('batman')
  })

  it('cancels a pending debounce when the user types again', async () => {
    const user = userEvent.setup()
    render(<QueueControls {...baseProps} />)
    const input = screen.getByPlaceholderText('Search...')

    await user.type(input, 'b')
    await user.type(input, 'a')
    await user.type(input, 't')
    expect(baseProps.onSearchChange).not.toHaveBeenCalled()

    await flushDebounce()
    expect(baseProps.onSearchChange).toHaveBeenCalledTimes(1)
    expect(baseProps.onSearchChange).toHaveBeenLastCalledWith('bat')
  })

  it('commits immediately when the user presses Enter with a pending debounce', () => {
    vi.useFakeTimers()
    render(<QueueControls {...baseProps} />)
    const input = screen.getByPlaceholderText('Search...')

    fireEvent.change(input, { target: { value: 'spider' } })
    expect(baseProps.onSearchChange).not.toHaveBeenCalled()
    fireEvent.keyDown(input, { key: 'Enter' })

    expect(baseProps.onSearchChange).toHaveBeenCalledTimes(1)
    expect(baseProps.onSearchChange).toHaveBeenCalledWith('spider')
    expect(vi.getTimerCount()).toBe(0)

    act(() => {
      vi.advanceTimersByTime(SEARCH_DEBOUNCE_MS)
    })
    expect(baseProps.onSearchChange).toHaveBeenCalledTimes(1)
  })

  it('does nothing on Enter when the field is empty (non-Enter branch coverage)', async () => {
    render(<QueueControls {...baseProps} />)
    const input = screen.getByPlaceholderText('Search...')

    fireEvent.keyDown(input, { key: 'a' })
    expect(baseProps.onSearchChange).not.toHaveBeenCalled()
  })

  it('handles Enter when no debounce is pending', async () => {
    render(<QueueControls {...baseProps} searchQuery="iron" />)
    const input = screen.getByPlaceholderText('Search...')

    fireEvent.keyDown(input, { key: 'Enter' })
    await waitFor(() =>
      expect(baseProps.onSearchChange).toHaveBeenCalledWith('iron'),
    )
  })

  it('commits a pending value on blur when local differs from committed', async () => {
    const user = userEvent.setup()
    render(<QueueControls {...baseProps} searchQuery="" />)
    const input = screen.getByPlaceholderText('Search...')

    await user.type(input, 'hulk')
    expect(baseProps.onSearchChange).not.toHaveBeenCalled()

    fireEvent.blur(input)
    await waitFor(() =>
      expect(baseProps.onSearchChange).toHaveBeenCalledWith('hulk'),
    )
  })

  it('commits on blur when local differs and no debounce is pending', async () => {
    render(<QueueControls {...baseProps} searchQuery="old" />)
    // SAFETY: getByPlaceholderText returns HTMLElement; test accesses value property
    const input = screen.getByPlaceholderText('Search...') as HTMLInputElement

    fireEvent.change(input, { target: { value: 'new' } })
    fireEvent.blur(input)

    await waitFor(() =>
      expect(baseProps.onSearchChange).toHaveBeenCalledWith('new'),
    )
  })

  it('does not commit on blur when local matches committed', () => {
    vi.useFakeTimers()
    render(<QueueControls {...baseProps} searchQuery="vision" />)
    const input = screen.getByPlaceholderText('Search...')

    expect(input).toHaveValue('vision')
    fireEvent.blur(input)
    act(() => {
      vi.advanceTimersByTime(SEARCH_DEBOUNCE_MS)
    })
    expect(baseProps.onSearchChange).not.toHaveBeenCalled()
  })

  it('syncs local value when searchQuery prop changes externally', async () => {
    const user = userEvent.setup()
    const { rerender } = render(<QueueControls {...baseProps} searchQuery="" />)
    // SAFETY: getByPlaceholderText returns HTMLElement; test accesses value property
    const input = screen.getByPlaceholderText('Search...') as HTMLInputElement

    await user.type(input, 'typed-')
    rerender(<QueueControls {...baseProps} searchQuery="from-parent" />)
    expect(input).toHaveValue('from-parent')
  })

  it('clears pending debounce timer on unmount', () => {
    vi.useFakeTimers()
    const { unmount } = render(<QueueControls {...baseProps} />)
    const input = screen.getByPlaceholderText('Search...')

    fireEvent.change(input, { target: { value: 'gone' } })
    expect(vi.getTimerCount()).toBe(1)
    unmount()
    expect(vi.getTimerCount()).toBe(0)

    act(() => {
      vi.advanceTimersByTime(SEARCH_DEBOUNCE_MS)
    })
    expect(baseProps.onSearchChange).not.toHaveBeenCalled()
  })

  it('renders plain-language sort labels', () => {
    render(<QueueControls {...baseProps} />)

    expect(screen.getByRole('button', { name: 'Position' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Title' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Recently added' })).toBeInTheDocument()
  })

  it('marks the active sort without competing with the add/more controls', () => {
    render(<QueueControls {...baseProps} sortBy="created" />)

    expect(screen.getByRole('button', { name: 'More' })).toBeInTheDocument()
    expect(screen.getByTestId('queue-add-series-desktop')).toBeInTheDocument()
    const active = screen.getByRole('button', { name: 'Recently added' })
    expect(active).toHaveAttribute('aria-pressed', 'true')
    expect(screen.getByRole('button', { name: 'Position' })).toHaveAttribute('aria-pressed', 'false')
    expect(screen.getByRole('button', { name: 'Title' })).toHaveAttribute('aria-pressed', 'false')
    expect(active.className).toContain('text-[var(--theme-comic-accent)]')
    expect(active.className).not.toMatch(/amber|stone-/)
  })

  it('carries the same quiet secondary signal as the Roll shuffle control (#3261, #6043)', () => {
    render(<QueueControls {...baseProps} />)

    // The maintenance menu is a secondary, non-destructive action: it must
    // read as the same quiet utility on Queue and Roll, never as a danger
    // control.
    const more = screen.getByRole('button', { name: 'More' })
    expect(more.className).toContain('action-quiet')
    expect(more.className).not.toContain('var(--theme-danger)')
  })

  it('invokes add, shuffle and sort callbacks', async () => {
    const user = userEvent.setup()
    render(<QueueControls {...baseProps} />)

    await user.click(screen.getByTestId('queue-add-series-desktop'))
    expect(baseProps.onAddSeries).toHaveBeenCalledTimes(1)

    await user.click(screen.getByRole('button', { name: 'More' }))
    await user.click(screen.getByRole('menuitem', { name: /shuffle/i }))
    expect(baseProps.onShuffle).toHaveBeenCalledTimes(1)

    await user.click(screen.getByRole('button', { name: 'Title' }))
    expect(baseProps.onSortChange).toHaveBeenCalledWith('alphabetical')
    await user.click(screen.getByRole('button', { name: 'Recently added' }))
    expect(baseProps.onSortChange).toHaveBeenCalledWith('created')
  })

  it('centers Add series button text vertically with items-center utility', () => {
    render(<QueueControls {...baseProps} />)

    const addButton = screen.getByTestId('queue-add-series-desktop')
    expect(addButton).toHaveClass('items-center')
  })

  it('Escape clears an in-flight search and cancels its old debounce', () => {
    vi.useFakeTimers()
    render(<QueueControls {...baseProps} />)
    const input = screen.getByPlaceholderText('Search...')

    fireEvent.change(input, { target: { value: 'stale search' } })
    fireEvent.keyDown(input, { key: 'Escape' })
    expect(input).toHaveValue('')
    expect(input).toHaveFocus()
    expect(baseProps.onSearchChange).toHaveBeenCalledExactlyOnceWith('')
    expect(vi.getTimerCount()).toBe(0)

    act(() => {
      vi.advanceTimersByTime(SEARCH_DEBOUNCE_MS)
    })
    expect(baseProps.onSearchChange).toHaveBeenCalledTimes(1)

    fireEvent.change(input, { target: { value: 'new search' } })
    act(() => {
      vi.advanceTimersByTime(SEARCH_DEBOUNCE_MS)
    })
    expect(baseProps.onSearchChange).toHaveBeenCalledTimes(2)
    expect(baseProps.onSearchChange).toHaveBeenLastCalledWith('new search')
  })

  it('the labeled clear button clears a committed search and preserves input focus', async () => {
    const user = userEvent.setup()
    render(<QueueControls {...baseProps} searchQuery="Batman" />)
    await user.click(screen.getByRole('button', { name: 'Clear search' }))
    expect(screen.getByPlaceholderText('Search...')).toHaveValue('')
    expect(screen.getByPlaceholderText('Search...')).toHaveFocus()
    expect(baseProps.onSearchChange).toHaveBeenCalledExactlyOnceWith('')
  })

  it('Escape on an empty search leaves the filter unchanged', () => {
    render(<QueueControls {...baseProps} />)
    fireEvent.keyDown(screen.getByPlaceholderText('Search...'), { key: 'Escape' })
    expect(baseProps.onSearchChange).not.toHaveBeenCalled()
  })

  it('exposes the issue maintenance filters as a pressed-button group', async () => {
    const user = userEvent.setup()
    render(<QueueControls {...baseProps} browseFilter="unmapped" />)

    const group = screen.getByRole('group', { name: 'Filter comics' })
    expect(group).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'All' })).toHaveAttribute('aria-pressed', 'false')
    expect(screen.getByRole('button', { name: 'Not matched' })).toHaveAttribute(
      'aria-pressed',
      'true',
    )

    await user.click(screen.getByRole('button', { name: 'Missing covers' }))
    expect(baseProps.onBrowseFilterChange).toHaveBeenCalledExactlyOnceWith('missing_cover')

    await user.click(screen.getByRole('button', { name: 'Upcoming' }))
    expect(baseProps.onBrowseFilterChange).toHaveBeenLastCalledWith('upcoming')

    await user.click(screen.getByRole('button', { name: 'Blocked' }))
    expect(baseProps.onBrowseFilterChange).toHaveBeenLastCalledWith('blocked')

    await user.click(screen.getByRole('button', { name: 'Ready to read' }))
    expect(baseProps.onBrowseFilterChange).toHaveBeenLastCalledWith('ready')
  })

  it('wraps the browse filters so Ready to read fits on a phone (#7828)', () => {
    render(<QueueControls {...baseProps} />)

    const group = screen.getByRole('group', { name: 'Filter comics' })
    expect(group).toHaveClass('flex-wrap')
    expect(screen.getByRole('button', { name: 'Ready to read' })).toBeInTheDocument()
  })

  it('shows the Removed count in the More menu and opens it in one pick (#7726)', async () => {
    const user = userEvent.setup()
    const onOpenRemoved = vi.fn()
    render(<QueueControls {...baseProps} removedCount={2} onOpenRemoved={onOpenRemoved} />)

    await user.click(screen.getByRole('button', { name: 'More' }))
    await user.click(screen.getByRole('menuitem', { name: /Removed \(2\)/ }))

    expect(onOpenRemoved).toHaveBeenCalledTimes(1)
  })

  it('hides the Removed entry at 0 or when the Queue cannot open it', async () => {
    const user = userEvent.setup()
    const { rerender } = render(
      <QueueControls {...baseProps} removedCount={0} onOpenRemoved={vi.fn()} />,
    )
    await user.click(screen.getByRole('button', { name: 'More' }))
    expect(screen.queryByRole('menuitem', { name: /Removed/ })).not.toBeInTheDocument()
    await user.keyboard('{Escape}')

    rerender(<QueueControls {...baseProps} removedCount={1} />)
    await user.click(screen.getByRole('button', { name: 'More' }))
    expect(screen.queryByRole('menuitem', { name: /Removed/ })).not.toBeInTheDocument()
  })

  it('reaches every maintenance action from the keyboard', async () => {
    const user = userEvent.setup()
    const onOpenRemoved = vi.fn()
    render(
      <QueueControls
        {...baseProps}
        removedCount={1}
        onOpenRemoved={onOpenRemoved}
      />,
    )

    const more = screen.getByRole('button', { name: 'More' })
    more.focus()
    await user.keyboard('{ArrowDown}')
    const items = screen.getAllByRole('menuitem')
    expect(items.map((item) => item.textContent)).toEqual([
      expect.stringContaining('Match series to ComicVine'),
      expect.stringContaining('Shuffle'),
      expect.stringContaining('Removed (1)'),
    ])
    expect(items[0]).toHaveFocus()
    await user.keyboard('{ArrowDown}{ArrowDown}')
    expect(items[2]).toHaveFocus()
    await user.keyboard('{Enter}')
    expect(onOpenRemoved).toHaveBeenCalledTimes(1)
    expect(more).toHaveFocus()
  })
})
