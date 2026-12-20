import { render, screen } from '../test/renderWithQueryClient'
import { describe, expect, it } from 'vitest'
import UpcomingReleaseSummary from '../pages/QueuePage/UpcomingReleaseSummary'
import type { ThreadUpcomingSummary } from '../types'

const summary: ThreadUpcomingSummary = {
  issue_count: 3,
  next_on_sale_date: '2026-12-16',
  issues: [
    { issue_id: 11, issue_number: '1', on_sale_date: '2026-12-16' },
    { issue_id: 12, issue_number: '2', on_sale_date: '2026-12-20' },
    { issue_id: 13, issue_number: '3', on_sale_date: '2026-12-24' },
  ],
  issue_limit_reached: false,
}

describe('UpcomingReleaseSummary', () => {
  it('keeps the next release and the complete count visible before expanding', () => {
    render(<UpcomingReleaseSummary upcoming={summary} />)

    expect(screen.getByTestId('queue-upcoming-summary')).toBeInTheDocument()
    expect(screen.getByText('Upcoming')).toBeVisible()
    expect(screen.getByText('next Dec 16')).toBeVisible()
    expect(screen.getByText('3 upcoming issues')).toBeVisible()
    // Native `details` keeps the issue rows available to keyboard and
    // screen-reader users without expanding the card by default.
    expect(screen.getByText('#1', { exact: false })).toBeInTheDocument()
    expect(screen.getByText('#2', { exact: false })).toBeInTheDocument()
    expect(screen.getByText('#3', { exact: false })).toBeInTheDocument()
  })

  it('discloses the bounded projection when more issues exist', () => {
    render(
      <UpcomingReleaseSummary
        upcoming={{ ...summary, issue_count: 25, issue_limit_reached: true }}
      />,
    )

    expect(screen.getByText('25 upcoming issues')).toBeVisible()
    expect(screen.getByText('More upcoming issues are not shown.')).toBeInTheDocument()
  })

  it('renders nothing without an upcoming projection', () => {
    const { container } = render(<UpcomingReleaseSummary upcoming={null} />)
    expect(container).toBeEmptyDOMElement()
  })
})
