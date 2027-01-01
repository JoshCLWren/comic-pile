import { fireEvent, render, screen } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { describe, expect, it, vi } from 'vitest'

import { CalculationDisplay } from '../components/CalculationDisplay'
import { DrilldownIssueList } from '../components/DrilldownIssueList'
import { ExclusionExplanation } from '../components/ExclusionExplanation'
import type { CreatorMetricCalculation, CreatorMetricIssue } from '../types/index'
import { issueCardsApi } from '../services/issueCardsApi'

function makeCalculation(overrides?: Partial<CreatorMetricCalculation>): CreatorMetricCalculation {
  return {
    formula: '9.0 total rating points ÷ 2 rated issues = 4.50★',
    numerator: '9.0 total rating points',
    denominator: '2 rated issues',
    percentage: '4.50★',
    ...overrides,
  }
}

function makeIssue(overrides?: Partial<CreatorMetricIssue>): CreatorMetricIssue {
  return {
    issue_id: 11,
    thread_id: 7,
    thread_title: 'Writer Book',
    issue_number: '1',
    status: 'read',
    effective_rating: 4.5,
    effective_rating_source: null,
    effective_rating_timestamp: null,
    creator_roles: ['writer'],
    exclusion_reason: null,
    ...overrides,
  }
}

vi.spyOn(issueCardsApi, 'fetchCards').mockResolvedValue([])

describe('CalculationDisplay', () => {
  it('renders the formula with numerator, denominator, and result', () => {
    render(<CalculationDisplay calculation={makeCalculation()} />)

    expect(screen.getByText('Calculation')).toBeInTheDocument()
    expect(
      screen.getByText('9.0 total rating points ÷ 2 rated issues = 4.50★'),
    ).toBeInTheDocument()
    expect(screen.getByText('Numerator')).toBeInTheDocument()
    expect(screen.getByText('Denominator')).toBeInTheDocument()
    expect(screen.getByText('Result')).toBeInTheDocument()
    expect(screen.getByText('4.50★')).toBeInTheDocument()
  })

  it('renders each formula line when the formula spans lines', () => {
    render(
      <CalculationDisplay
        calculation={makeCalculation({
          formula: '2 rated issues sorted by rating\nmiddle value (#1) = 4.0★',
        })}
      />,
    )

    expect(screen.getByText('2 rated issues sorted by rating')).toBeInTheDocument()
    expect(screen.getByText('middle value (#1) = 4.0★')).toBeInTheDocument()
  })

  it('omits denominator and result sections when they are absent', () => {
    render(
      <CalculationDisplay
        calculation={makeCalculation({ denominator: null, percentage: null })}
      />,
    )

    expect(screen.queryByText('Denominator')).not.toBeInTheDocument()
    expect(screen.queryByText('Result')).not.toBeInTheDocument()
    expect(screen.getByText('Numerator')).toBeInTheDocument()
  })
})

describe('DrilldownIssueList', () => {
  it('explains an empty metric instead of rendering rows', () => {
    render(
      <MemoryRouter>
        <DrilldownIssueList issues={[]} />
      </MemoryRouter>,
    )

    expect(screen.getByText('No issues found for this metric.')).toBeInTheDocument()
  })

  it('links each issue to its thread with a compact trigger and disclosed role context (#8278)', () => {
    render(
      <MemoryRouter>
        <DrilldownIssueList
          issues={[
            makeIssue(),
            makeIssue({
              issue_id: 12,
              issue_number: '2',
              status: 'unread',
              effective_rating: null,
              creator_roles: [],
              exclusion_reason: 'No stored effective rating',
            }),
          ]}
        />
      </MemoryRouter>,
    )

    const links = screen.getAllByRole('link')
    expect(links).toHaveLength(2)
    // Metric drilldown rows deep-link to the exact canonical issue (#3626).
    expect(links[0].getAttribute('href')).toBe('/thread/7?issue=11#issue-11')
    expect(links[1].getAttribute('href')).toBe('/thread/7?issue=12#issue-12')
    expect(links[0]).toHaveClass('min-h-11')

    // The shared trigger owns identity, read state and rating once.
    const readTrigger = screen.getByRole('button', { name: 'Reading and ComicVine match actions for Writer Book #1' })
    expect(readTrigger).toHaveTextContent('Read · Rated 4.5 · Read / Rate / Match')
    expect(readTrigger).toHaveClass('min-h-11')
    const unreadTrigger = screen.getByRole('button', { name: 'Reading and ComicVine match actions for Writer Book #2' })
    expect(unreadTrigger).toHaveTextContent('Unread · Read / Rate / Match')
    expect(screen.queryByText('4.5 / 5')).not.toBeInTheDocument()
    expect(screen.queryByText('Read', { exact: true })).not.toBeInTheDocument()
    expect(screen.queryByText('Unread', { exact: true })).not.toBeInTheDocument()
    expect(screen.queryByText('writer')).not.toBeInTheDocument()
    expect(screen.queryByText('No stored effective rating')).not.toBeInTheDocument()

    const toggles = screen.getAllByRole('button', { name: /Show details for issue #/ })
    expect(toggles).toHaveLength(2)
    expect(toggles[0]).toHaveClass('min-h-11', 'sm:min-h-9')
    expect(toggles[0]).toHaveAttribute('aria-expanded', 'false')
    expect(toggles[0]).not.toHaveAttribute('aria-controls')
    fireEvent.click(toggles[0])
    const hideFirst = screen.getByRole('button', { name: 'Hide details for issue #1' })
    expect(hideFirst).toHaveAttribute('aria-expanded', 'true')
    const details = screen.getByTestId('drilldown-issue-details-11')
    expect(hideFirst).toHaveAttribute('aria-controls', details.id)
    expect(details).toHaveTextContent('writer')
    expect(details).not.toHaveTextContent('No stored effective rating')
    fireEvent.click(screen.getByRole('button', { name: 'Show details for issue #2' }))
    expect(screen.getByTestId('drilldown-issue-details-12'))
      .toHaveTextContent('No stored effective rating')
  })

  it('omits the Details disclosure when a row has no secondary evidence', () => {
    render(
      <MemoryRouter>
        <DrilldownIssueList
          issues={[makeIssue({ creator_roles: [], exclusion_reason: null, effective_rating_source: null })]}
        />
      </MemoryRouter>,
    )

    expect(screen.getByRole('button', { name: 'Reading and ComicVine match actions for Writer Book #1' }))
      .toHaveTextContent('Read · Rated 4.5 · Read / Rate / Match')
    expect(screen.queryByRole('button', { name: /details for issue #/ })).not.toBeInTheDocument()
  })
})

describe('ExclusionExplanation', () => {
  it('renders nothing when every issue is included', () => {
    const { container } = render(<ExclusionExplanation excludedIssues={[]} totalExcluded={0} />)

    expect(container).toBeEmptyDOMElement()
  })

  it('groups excluded issues by reason and reveals them on toggle', () => {
    render(
      <ExclusionExplanation
        excludedIssues={[
          makeIssue({ issue_id: 12, exclusion_reason: 'No stored effective rating' }),
          makeIssue({ issue_id: 13, exclusion_reason: 'No stored effective rating' }),
          makeIssue({
            issue_id: 14,
            exclusion_reason: 'Creator only credited in a non-headline role',
          }),
        ]}
        totalExcluded={3}
      />,
    )

    expect(screen.getByText('3 not included')).toBeInTheDocument()
    expect(screen.getByText('No stored effective rating')).toBeInTheDocument()
    expect(
      screen.getByText('Creator only credited in a non-headline role'),
    ).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Show excluded issues' }))
    expect(screen.getByRole('button', { name: 'Hide excluded issues' })).toBeInTheDocument()
  })

  it('exposes the shared exact-issue action for each visible excluded issue', () => {
    render(
      <ExclusionExplanation
        excludedIssues={[
          makeIssue({ issue_id: 12, exclusion_reason: 'No stored effective rating' }),
        ]}
        totalExcluded={1}
      />,
    )

    fireEvent.click(screen.getByRole('button', { name: 'Show excluded issues' }))
    expect(screen.getByTestId('issue-card-trigger-12')).toBeInTheDocument()
  })

  it('caps each reason at five visible issues and explains the remaining count', () => {
    const capped = Array.from({ length: 6 }, (_, index) =>
      makeIssue({
        issue_id: 30 + index,
        exclusion_reason: 'No stored effective rating',
        status: index === 0 ? 'unread' : 'read',
      }),
    )
    render(
      <ExclusionExplanation
        excludedIssues={[...capped, makeIssue({ issue_id: 40, exclusion_reason: null })]}
        totalExcluded={7}
      />,
    )

    fireEvent.click(screen.getByRole('button', { name: 'Show excluded issues' }))

    expect(screen.getByText('... and 1 more')).toBeInTheDocument()
    expect(screen.getByText('No specific reason')).toBeInTheDocument()
    expect(screen.getByText('6 issues')).toBeInTheDocument()
    expect(screen.getByText('1 issue')).toBeInTheDocument()
  })
})
