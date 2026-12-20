import { render, screen } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { describe, expect, it } from 'vitest'
import { AuthoredOrderExplanation } from '../components/AuthoredOrderExplanation'
import {
  compareIssueNumbers,
  findAuthoredOrderConflicts,
  numericIssueNumber,
  proposeAuthoredOrderCorrection,
  type AuthoredOrderEntry,
} from '../utils/authoredOrder'

const entry = (issueId: number, issueNumber: string, position: number): AuthoredOrderEntry => ({
  issue_id: issueId,
  issue_number: issueNumber,
  thread_id: 3,
  series_name: 'Synthetic Series',
  position,
})

describe('#4657 authored-order conflict explanation', () => {
  it('parses numeric issue labels and compares decimal suffixes naturally', () => {
    expect(numericIssueNumber('109')).toBe(109)
    expect(numericIssueNumber('1.5')).toBe(1.5)
    expect(numericIssueNumber('Annual 2')).toBeNull()
    expect(compareIssueNumbers('1.9', '1.10')).toBe(-1)
    expect(compareIssueNumbers('1.10', '1.9')).toBe(1)
    expect(compareIssueNumbers('1.10', '1.10')).toBe(0)
    expect(compareIssueNumbers('Annual', '1')).toBeNull()
  })

  it('detects a higher authored number placed before a lower one', () => {
    const conflicts = findAuthoredOrderConflicts([
      entry(10, '109', 1),
      entry(11, '105', 2),
    ])
    expect(conflicts).toHaveLength(1)
    expect(conflicts[0].message).toBe('This list places #109 before #105.')
  })

  it('does not flag ascending or non-numeric sequences', () => {
    expect(findAuthoredOrderConflicts([entry(10, '105', 1), entry(11, '109', 2)])).toEqual([])
    expect(findAuthoredOrderConflicts([entry(10, 'Annual', 1), entry(11, '109', 2)])).toEqual([])
  })

  it('uses provider numbering or the overall alias when comparing publication order', () => {
    const providerConflict = findAuthoredOrderConflicts([
      { ...entry(10, '1', 1), provider_issue_number: '109' },
      { ...entry(11, '2', 2), provider_issue_number: '105' },
    ])
    expect(providerConflict[0].message).toBe('This list places #109 before #105.')

    const aliasConflict = findAuthoredOrderConflicts([
      { ...entry(10, '1', 1), issue_number_alias: '109' },
      { ...entry(11, '2', 2), issue_number_alias: '105' },
    ])
    expect(aliasConflict[0].message).toBe('This list places #109 before #105.')
    expect(findAuthoredOrderConflicts([
      { ...entry(10, '109', 1), provider_issue_number: '105' },
      { ...entry(11, '105', 2), provider_issue_number: '109' },
    ])).toEqual([])
  })

  it('does not mix provider numbering with an unmapped authored number', () => {
    expect(findAuthoredOrderConflicts([
      { ...entry(10, '1', 1), provider_issue_number: '101' },
      entry(11, '2', 2),
    ])).toEqual([])
    expect(findAuthoredOrderConflicts([
      { ...entry(10, '1', 1), provider_issue_number: '101' },
      { ...entry(11, '2', 2), issue_number_alias: '102' },
    ])).toEqual([])
  })

  it('preserves conventional decimal issue order', () => {
    expect(findAuthoredOrderConflicts([
      entry(10, '1.9', 1),
      entry(11, '1.10', 2),
    ])).toEqual([])
    const conflicts = findAuthoredOrderConflicts([
      entry(10, '1.10', 1),
      entry(11, '1.9', 2),
    ])
    expect(conflicts).toHaveLength(1)
    expect(conflicts[0].message).toBe('This list places #1.10 before #1.9.')
  })

  it('compares only consecutive placements from the same series', () => {
    const otherSeries = { ...entry(12, '1', 2), thread_id: 4, series_name: 'Other Synthetic Series' }
    expect(findAuthoredOrderConflicts([
      entry(10, '109', 1),
      otherSeries,
    ])).toEqual([])
    expect(findAuthoredOrderConflicts([
      entry(10, '109', 1),
      otherSeries,
      entry(11, '105', 3),
    ])).toHaveLength(1)
  })

  it('explains the conflict, keeps authored order authoritative, and links the existing editor', () => {
    render(
      <MemoryRouter>
        <AuthoredOrderExplanation
          listId={12}
          entries={[entry(10, '109', 1), entry(11, '105', 2)]}
        />
      </MemoryRouter>,
    )
    expect(screen.getByTestId('authored-order-conflict')).toBeInTheDocument()
    expect(screen.getByText('This list places #109 before #105.')).toBeInTheDocument()
    expect(screen.getByText(/authored order stays authoritative/i)).toBeInTheDocument()
    const link = screen.getByTestId('recovery-review-reading-order')
    expect(link).toHaveAttribute('href', '/reading-lists/12')
    expect(link).toHaveTextContent('Review reading order')
    expect(screen.queryByTestId('recovery-map-exact-issue')).toBeNull()
  })

  it('renders nothing when the authored order agrees with numbering', () => {
    const { container } = render(
      <MemoryRouter>
        <AuthoredOrderExplanation
          listId={12}
          entries={[entry(10, '105', 1), entry(11, '109', 2)]}
        />
      </MemoryRouter>,
    )
    expect(container).toBeEmptyDOMElement()
  })

  it('proposes a local ascending correction without moving other series', () => {
    const proposal = proposeAuthoredOrderCorrection([
      entry(10, '109', 1),
      { ...entry(12, '1', 2), thread_id: 4, series_name: 'Other Synthetic Series' },
      entry(11, '105', 3),
    ])

    expect(proposal?.map((item) => item.issue_id)).toEqual([11, 12, 10])
    expect(proposal?.map((item) => item.issue_number)).toEqual(['105', '1', '109'])
  })

  it('leaves non-numeric issue labels in place when proposing a correction', () => {
    const proposal = proposeAuthoredOrderCorrection([
      entry(10, '109', 1),
      entry(11, '105', 2),
      entry(12, 'Annual', 3),
    ])

    expect(proposal?.map((item) => item.issue_number)).toEqual(['105', '109', 'Annual'])
  })

  it('returns no proposal when there is nothing to correct', () => {
    expect(proposeAuthoredOrderCorrection([
      entry(10, '105', 1),
      entry(11, '109', 2),
    ])).toBeNull()
  })
})
