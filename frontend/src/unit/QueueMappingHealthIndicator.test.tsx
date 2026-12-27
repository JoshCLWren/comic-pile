import { describe, it, expect, vi } from 'vitest'
import '@testing-library/jest-dom/vitest'
import { render, screen } from '../test/renderWithQueryClient'
import QueueMappingHealthIndicator from '../pages/QueuePage/QueueMappingHealthIndicator'

describe('QueueMappingHealthIndicator', () => {
  it('keeps Match series reachable for confirmed IDs with missing metadata', () => {
    render(<QueueMappingHealthIndicator mapping={{ status: 'fully_mapped', tracked_issue_count: 36,
      confirmed_issue_count: 36, needs_mapping_count: 0, needs_review_count: 0,
      metadata_missing_count: 29 }} onMapSeries={vi.fn()} />)
    expect(screen.getByText('29 issues are missing details')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Match series' })).toBeInTheDocument()
  })

  it('is quiet for fully_mapped', () => {
    const { container } = render(
      <QueueMappingHealthIndicator
        mapping={{ status: 'fully_mapped', tracked_issue_count: 5, confirmed_issue_count: 5, needs_mapping_count: 0, needs_review_count: 0, metadata_missing_count: 0 }}
      />,
    )
    expect(container.firstChild).toBeNull()
  })

  it('is quiet for not_applicable', () => {
    const { container } = render(
      <QueueMappingHealthIndicator
        mapping={{ status: 'not_applicable', tracked_issue_count: 0, confirmed_issue_count: 0, needs_mapping_count: 0, needs_review_count: 0, metadata_missing_count: 0 }}
      />,
    )
    expect(container.firstChild).toBeNull()
  })

  it('shows unresolved count and Match series button', () => {
    render(
      <QueueMappingHealthIndicator
        mapping={{ status: 'unresolved', tracked_issue_count: 4, confirmed_issue_count: 0, needs_mapping_count: 4, needs_review_count: 0, metadata_missing_count: 0 }}
        onMapSeries={vi.fn()}
      />,
    )
    expect(screen.getByText('4 issues need a ComicVine match')).toBeInTheDocument()
    expect(screen.getByTestId('queue-map-series-btn')).toBeInTheDocument()
  })

  it('uses singular wording for one unmapped issue', () => {
    render(
      <QueueMappingHealthIndicator
        mapping={{ status: 'unresolved', tracked_issue_count: 1, confirmed_issue_count: 0, needs_mapping_count: 1, needs_review_count: 0, metadata_missing_count: 0 }}
        onMapSeries={vi.fn()}
      />,
    )
    expect(screen.getByText('1 issue needs a ComicVine match')).toBeInTheDocument()
  })

  it('shows partial count without button when callback omitted', () => {
    render(
      <QueueMappingHealthIndicator
        mapping={{ status: 'partial', tracked_issue_count: 10, confirmed_issue_count: 3, needs_mapping_count: 7, needs_review_count: 0, metadata_missing_count: 0 }}
      />,
    )
    expect(screen.getByText('3 of 10 matched')).toBeInTheDocument()
    expect(screen.queryByTestId('queue-map-series-btn')).toBeNull()
  })

  it('distinguishes needs_review with review text instead of mapping text', () => {
    render(
      <QueueMappingHealthIndicator
        mapping={{ status: 'needs_review', tracked_issue_count: 2, confirmed_issue_count: 1, needs_mapping_count: 0, needs_review_count: 1, metadata_missing_count: 0 }}
        onMapSeries={vi.fn()}
      />,
    )
    expect(screen.getByText('1 issue needs review')).toBeInTheDocument()
    expect(screen.queryByText(/need a ComicVine match/)).toBeNull()
  })

  it('exposes status as text/ARIA, not color alone', () => {
    render(
      <QueueMappingHealthIndicator
        mapping={{ status: 'needs_review', tracked_issue_count: 2, confirmed_issue_count: 1, needs_mapping_count: 0, needs_review_count: 1, metadata_missing_count: 0 }}
        onMapSeries={vi.fn()}
      />,
    )
    const indicator = screen.getByTestId('queue-mapping-health-indicator')
    expect(indicator).toHaveAttribute('aria-label', '1 issue needs review')
  })

  it('calls onMapSeries when button clicked', () => {
    const onMapSeries = vi.fn()
    render(
      <QueueMappingHealthIndicator
        mapping={{ status: 'unresolved', tracked_issue_count: 1, confirmed_issue_count: 0, needs_mapping_count: 1, needs_review_count: 0, metadata_missing_count: 0 }}
        onMapSeries={onMapSeries}
      />,
    )
    screen.getByTestId('queue-map-series-btn').click()
    expect(onMapSeries).toHaveBeenCalledTimes(1)
  })
})
