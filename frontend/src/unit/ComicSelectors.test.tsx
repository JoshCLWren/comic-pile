import { fireEvent, render, screen, within } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'

import {
  ContinuityIssueRangeSelector,
  ContinuityIssueSelector,
  ContinuityThreadSelector,
} from '../components/continuity/ComicSelectors'
import type { Issue, ThreadListItem } from '../types'

// SAFETY: test fixture supplies only the fields the selector reads
const threads = [
  { id: 1, title: 'Alpha Flight', issues_remaining: 5, total_issues: 10, queue_position: 1, status: 'active', is_blocked: false, blocking_reasons: [], last_activity_at: null, created_at: '2026-01-01T00:00:00Z' },
  { id: 2, title: 'New Mutants', issues_remaining: 3, total_issues: 12, queue_position: 2, status: 'active', is_blocked: false, blocking_reasons: [], last_activity_at: null, created_at: '2026-01-01T00:00:00Z' },
] as ThreadListItem[]
const thread = threads[0]

// SAFETY: test fixture supplies only the fields the selector reads
const issues = [
  { id: 11, issue_number: 'Annual 1' },
  { id: 12, issue_number: '1/2' },
  { id: 13, issue_number: 'Omega' },
] as Issue[]

describe('continuity comic selectors', () => {
  it('searches threads by human-readable title and returns the selected thread object', () => {
    const onChange = vi.fn()
    render(<ContinuityThreadSelector threads={threads} value={null} onChange={onChange} />)

    const search = screen.getByRole('searchbox')
    fireEvent.change(search, { target: { value: 'mutants' } })

    expect(screen.queryByText('Alpha Flight')).not.toBeInTheDocument()
    fireEvent.click(screen.getByRole('option', { name: /New Mutants/i }))
    expect(onChange).toHaveBeenCalledWith(threads[1])
  })

  it('moves keyboard focus from search to the first matching result', () => {
    render(<ContinuityThreadSelector threads={threads} value={null} onChange={vi.fn()} />)

    const search = screen.getByRole('searchbox')
    fireEvent.change(search, { target: { value: 'Alpha' } })
    fireEvent.keyDown(search, { key: 'ArrowDown' })

    expect(screen.getByRole('option', { name: /Alpha Flight/i })).toHaveFocus()
  })

  it('handles current-value editing, exclusions, empty results, loading, errors, and disabled state', () => {
    const onChange = vi.fn()
    const { rerender } = render(
      <ContinuityThreadSelector
        threads={threads}
        value={threads[0]}
        onChange={onChange}
        excludeThreadId={2}
      />,
    )

    const search = screen.getByRole('searchbox')
    expect(search).toHaveValue('Alpha Flight')
    expect(screen.queryByText('New Mutants')).not.toBeInTheDocument()

    search.focus()
    fireEvent.change(search, { target: { value: 'no match' } })
    expect(onChange).toHaveBeenLastCalledWith(null)
    expect(screen.getByText('No matching comics found.')).toBeInTheDocument()
    fireEvent.keyDown(search, { key: 'ArrowDown' })
    expect(search).toHaveFocus()

    rerender(
      <ContinuityThreadSelector
        threads={threads}
        value={null}
        onChange={onChange}
        isLoading
      />,
    )
    expect(screen.getByText('Loading comics…')).toBeInTheDocument()

    rerender(
      <ContinuityThreadSelector
        threads={threads}
        value={null}
        onChange={onChange}
        error="Could not load comics"
      />,
    )
    expect(screen.getByText('Could not load comics')).toBeInTheDocument()

    rerender(
      <ContinuityThreadSelector threads={threads} value={null} onChange={onChange} disabled />,
    )
    expect(screen.getByRole('searchbox')).toBeDisabled()
  })

  it('syncs the thread search text when the selected value changes', () => {
    const { rerender } = render(
      <ContinuityThreadSelector threads={threads} value={threads[0]} onChange={vi.fn()} />,
    )
    expect(screen.getByRole('searchbox')).toHaveValue('Alpha Flight')

    rerender(<ContinuityThreadSelector threads={threads} value={threads[1]} onChange={vi.fn()} />)
    expect(screen.getByRole('searchbox')).toHaveValue('New Mutants')
  })

  it('selects arbitrary human-facing issue identifiers without numeric parsing', () => {
    const onChange = vi.fn()
    render(<ContinuityIssueSelector issues={issues} value={null} onChange={onChange} />)

    fireEvent.change(screen.getByRole('combobox'), { target: { value: '13' } })
    expect(onChange).toHaveBeenCalledWith(issues[2])
    expect(screen.getByRole('option', { name: '#Omega' })).toBeInTheDocument()
    expect(screen.getByRole('option', { name: '#Annual 1' })).toBeInTheDocument()
    expect(screen.getByRole('option', { name: '#1/2' })).toBeInTheDocument()
  })

  it('covers issue loading, empty, error, disabled, and cleared-selection states', () => {
    const onChange = vi.fn()
    const { rerender } = render(
      <ContinuityIssueSelector issues={issues} value={issues[0]} onChange={onChange} />,
    )
    fireEvent.change(screen.getByRole('combobox'), { target: { value: '' } })
    expect(onChange).toHaveBeenLastCalledWith(null)

    rerender(<ContinuityIssueSelector issues={[]} value={null} onChange={onChange} isLoading />)
    expect(screen.getByText('Loading issues…')).toBeInTheDocument()
    // Loading state is honest: select is disabled AND a visible progress
    // indicator explains why (#3308 — previously looked like a broken control).
    expect(screen.getByRole('combobox')).toBeDisabled()
    expect(screen.getByRole('combobox')).toHaveAttribute('aria-busy', 'true')
    expect(screen.getByRole('status')).toHaveTextContent('Fetching all issues…')

    rerender(
      <ContinuityIssueSelector issues={[]} value={null} onChange={onChange} error="Issue load failed" />,
    )
    expect(screen.getByText('Issue load failed')).toBeInTheDocument()

    rerender(<ContinuityIssueSelector issues={[]} value={null} onChange={onChange} />)
    expect(screen.getByText('No issues available')).toBeInTheDocument()

    rerender(<ContinuityIssueSelector issues={issues} value={null} onChange={onChange} disabled />)
    expect(screen.getByRole('combobox')).toBeDisabled()
    // Disabled-but-not-loading shows no progress indicator.
    expect(screen.queryByRole('status')).not.toBeInTheDocument()

    // Test that the issue selector is enabled when not disabled (e.g., when a thread is selected)
    rerender(<ContinuityIssueSelector issues={issues} value={null} onChange={onChange} />)
    expect(screen.getByRole('combobox')).not.toBeDisabled()
    expect(screen.getByRole('combobox')).not.toHaveAttribute('aria-busy', 'true')
  })

  it('builds ordered ranges from issue labels and rejects reversed order without exposing positions', () => {
    const onChange = vi.fn()
    render(
      <ContinuityIssueRangeSelector
        thread={thread}
        issues={issues}
        value={null}
        onChange={onChange}
      />,
    )

    const [start, end] = screen.getAllByRole('combobox')
    fireEvent.change(start, { target: { value: '11' } })
    fireEvent.change(end, { target: { value: '13' } })

    expect(onChange).toHaveBeenLastCalledWith({
      thread,
      startIssue: issues[0],
      endIssue: issues[2],
    })
    expect(screen.queryByText(/position/i)).not.toBeInTheDocument()

    fireEvent.change(start, { target: { value: '13' } })
    fireEvent.change(end, { target: { value: '11' } })
    expect(screen.getByRole('alert')).toHaveTextContent('Choose a valid issue range in reading order.')
    expect(onChange).toHaveBeenLastCalledWith(null)
  })

  it('publishes null for incomplete ranges and resyncs draft values from props', () => {
    const onChange = vi.fn()
    const { rerender } = render(
      <ContinuityIssueRangeSelector
        thread={thread}
        issues={issues}
        value={{ thread, startIssue: issues[0], endIssue: issues[2] }}
        onChange={onChange}
      />,
    )
    const [start, end] = screen.getAllByRole('combobox')
    expect(start).toHaveValue('11')
    expect(end).toHaveValue('13')

    fireEvent.change(end, { target: { value: '' } })
    expect(onChange).toHaveBeenLastCalledWith(null)

    rerender(
      <ContinuityIssueRangeSelector
        thread={thread}
        issues={issues}
        value={{ thread, startIssue: issues[1], endIssue: issues[2] }}
        onChange={onChange}
      />,
    )
    const [resyncedStart, resyncedEnd] = screen.getAllByRole('combobox')
    expect(resyncedStart).toHaveValue('12')
    expect(resyncedEnd).toHaveValue('13')
  })

  it('shows no unfiltered dump on empty search and requires typing to show results', () => {
    render(<ContinuityThreadSelector threads={threads} value={null} onChange={vi.fn()} />)

    expect(screen.getByText('Type to search comics')).toBeInTheDocument()
    expect(screen.queryByRole('listbox')).not.toBeInTheDocument()

    const search = screen.getByRole('searchbox')
    fireEvent.change(search, { target: { value: 'Alpha' } })
    expect(screen.getByRole('listbox')).toBeInTheDocument()
    expect(screen.getByRole('option', { name: /Alpha Flight/i })).toBeInTheDocument()
    expect(screen.queryByText('Type to search comics')).not.toBeInTheDocument()
  })

  it('distinguishes ambiguous series with issue counts in selector options', () => {
    // SAFETY: test fixture supplies only the fields the selector reads
    const ambiguous = [
      { id: 1, title: 'Starman', issues_remaining: 61, total_issues: 80, queue_position: 1, status: 'active', is_blocked: false, blocking_reasons: [], last_activity_at: null, created_at: '2026-01-01T00:00:00Z' },
      { id: 2, title: 'Starman (Vol. 2) (1994 - 2001)', issues_remaining: 3, total_issues: 12, queue_position: 2, status: 'active', is_blocked: false, blocking_reasons: [], last_activity_at: null, created_at: '2026-01-01T00:00:00Z' },
    ] as ThreadListItem[]
    render(<ContinuityThreadSelector threads={ambiguous} value={null} onChange={vi.fn()} />)

    const search = screen.getByRole('searchbox')
    fireEvent.change(search, { target: { value: 'Starman' } })

    const options = screen.getAllByRole('option')
    expect(options).toHaveLength(2)
    expect(options[0]).toHaveTextContent('61 remaining')
    expect(options[1]).toHaveTextContent('3 remaining')
    expect(options[0]).toHaveTextContent('80 total')
  })

  it('keeps the full selected series title readable instead of a clipped single-line value', () => {
    const longTitle =
      'B.P.R.D.: PLAGUE OF FROGS (COMPLETE OMNIBUS COLLECTION, NEW PRINTING 2025)'
    // SAFETY: test fixture supplies only the fields the selector reads
    const longThread = {
      id: 3,
      title: longTitle,
      issues_remaining: 2,
      total_issues: 2,
      queue_position: 1,
      status: 'active',
      is_blocked: false,
      blocking_reasons: [],
      last_activity_at: null,
      created_at: '2026-01-01T00:00:00Z',
    } as ThreadListItem
    const onChange = vi.fn()
    const { rerender } = render(
      <ContinuityThreadSelector threads={[longThread]} value={longThread} onChange={onChange} />,
    )

    const search = screen.getByRole('searchbox')
    expect(search).toHaveValue(longTitle)

    // The full string (including the distinguishing suffix) is rendered as
    // wrapping text, never an ellipsis-only value in the search input.
    const selectedValue = screen.getByTestId('selected-thread-value')
    expect(selectedValue).toHaveTextContent(longTitle)

    const titleLine = within(selectedValue).getByTestId('selected-thread-title')
    expect(titleLine).toHaveTextContent(longTitle)
    expect(titleLine.textContent).toContain(longTitle.slice(-12))
    expect(titleLine.className).not.toContain('truncate')
    expect(titleLine.className).not.toContain('nowrap')

    // Editing the search still clears the selection as before.
    fireEvent.change(search, { target: { value: 'B.P.R.D.' } })
    expect(onChange).toHaveBeenLastCalledWith(null)

    // Clearing the selection removes the full-title readout.
    rerender(<ContinuityThreadSelector threads={[longThread]} value={null} onChange={onChange} />)
    expect(screen.queryByTestId('selected-thread-value')).not.toBeInTheDocument()
  })

  it('shows the selected title while the suggestion list stays open after selection', () => {
    // SAFETY: test fixture supplies only the fields the selector reads
    const longThread = {
      id: 4,
      title: 'Starman (Vol. 2) (1994 - 2001)',
      issues_remaining: 3,
      total_issues: 12,
      queue_position: 2,
      status: 'active',
      is_blocked: false,
      blocking_reasons: [],
      last_activity_at: null,
      created_at: '2026-01-01T00:00:00Z',
    } as ThreadListItem
    const onChange = vi.fn()
    render(
      <ContinuityThreadSelector threads={[longThread]} value={longThread} onChange={onChange} />,
    )

    expect(screen.getByTestId('selected-thread-title')).toHaveTextContent(
      'Starman (Vol. 2) (1994 - 2001)',
    )
    expect(screen.getByRole('option', { name: /Starman \(Vol\. 2\) \(1994 - 2001\)/i }))
      .toBeInTheDocument()
  })

  it('renders form label with semantic deslopified class instead of all-caps pattern', () => {
    const onChange = vi.fn()
    render(<ContinuityThreadSelector threads={threads} value={null} onChange={onChange} />)

    const label = screen.getByRole('searchbox').closest('label')
    // Deslopify: replaced text-[10px] font-bold uppercase tracking-widest with text-sm font-medium
    expect(label).toHaveClass('text-sm')
    expect(label).toHaveClass('font-medium')
    // Old all-caps pattern should NOT be present
    expect(label).not.toHaveClass('uppercase')
    expect(label).not.toHaveClass('text-[10px]')
  })

  it('renders selected series text with semantic deslopified class', () => {
    render(
      <ContinuityThreadSelector threads={threads} value={threads[0]} onChange={vi.fn()} />,
    )

    const selectedValue = screen.getByTestId('selected-thread-value')
    const seriesText = selectedValue.querySelector('p')
    // Deslopify: replaced text-[10px] font-bold uppercase tracking-widest with text-sm
    expect(seriesText).toHaveClass('text-sm')
    expect(seriesText).not.toHaveClass('uppercase')
    expect(seriesText).not.toHaveClass('text-[10px]')
  })

  it('renders issue selector label with semantic deslopified class', () => {
    const onChange = vi.fn()
    render(
      <ContinuityIssueSelector issues={issues} value={issues[0]} onChange={onChange} />,
    )

    const label = screen.getByRole('combobox').closest('label')
    // Deslopify: replaced text-[10x] font-bold uppercase tracking-widest with text-sm font-medium
    expect(label).toHaveClass('text-sm')
    expect(label).toHaveClass('font-medium')
    expect(label).not.toHaveClass('uppercase')
    expect(label).not.toHaveClass('text-[10px]')
  })

  it('renders fieldset legend with semantic deslopified class', () => {
    render(
      <ContinuityIssueRangeSelector
        thread={thread}
        issues={issues}
        value={null}
        onChange={vi.fn()}
      />,
    )

    // The legend element is rendered inside the fieldset with deslopified classes;
    // the testing library's getByRole doesn't surface fieldset/legend in this jsdom,
    // so we use document.querySelector directly
    const legend = document.querySelector('legend')
    expect(legend).not.toBeNull()
    // Deslopify: replaced text-[10px] font-bold uppercase tracking-widest with text-sm font-medium
    expect(legend).toHaveClass('text-sm')
    expect(legend).toHaveClass('font-medium')
    expect(legend).not.toHaveClass('uppercase')
    expect(legend).not.toHaveClass('text-[10px]')
  })
})
