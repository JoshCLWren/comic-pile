/**
 * Fixed result skeletons (#7545).
 *
 * Summary, tags, credits and prediction used to arrive separately and
 * push the result screen around. Each section now reserves its loaded
 * slot while its read is in flight: the prediction keeps a two-line
 * minimum with a skeleton provenance line, the tag list keeps a heading
 * plus chip row, and the offer-seeded details keep their credits/tag
 * slots. A settled empty result still renders nothing.
 */
import { MemoryRouter } from 'react-router-dom'
import { afterEach, describe, expect, it } from 'vitest'
import { cleanup, render, screen } from '../test/renderWithQueryClient'
import { TagChips } from '../components/Tags/TagChips'
import { AffinityEstimate } from '../pages/RollPage/components/IssueAffinityPanel'
import { RollResultDetails } from '../pages/RollPage/components/RollResultDetails'
import type { IssueAffinityResponse } from '../services/api-issues'
import { cast } from '../utils/cast'

afterEach(() => cleanup())

describe('result skeletons (#7545)', () => {
  it('prediction reserves its provenance line while loading', () => {
    render(<AffinityEstimate isPending isError={false} />)
    const panel = screen.getByTestId('issue-affinity-panel')
    expect(panel).toHaveTextContent('Loading…')
    expect(panel.className).toContain('min-h-9')
    expect(screen.getByTestId('issue-affinity-skeleton')).toBeInTheDocument()
  })

  it('prediction drops the skeleton once the estimate lands', () => {
    render(
      <AffinityEstimate
        isPending={false}
        isError={false}
        data={cast<IssueAffinityResponse>({
          issue_id: 10, status: 'insufficient_history', estimate: 3.5,
          personal_mean: null, model: 'fallback_equal_namespaces',
          history_rows: 0, matching_evidence_issues: 0, contributions: [],
        })}
      />,
    )
    expect(screen.getByTestId('issue-affinity-panel')).toHaveTextContent('3.5 / 5')
    expect(screen.queryByTestId('issue-affinity-skeleton')).toBeNull()
  })

  it('grouped tags reserve a heading and chip row while loading', () => {
    render(
      <MemoryRouter>
        <TagChips isPending groupTags />
      </MemoryRouter>,
    )
    const skeleton = screen.getByTestId('tag-chips-skeleton')
    expect(skeleton).toHaveTextContent('Loading tags…')
    // One heading bar plus the chip row's three chip bars.
    expect(skeleton.querySelectorAll('[aria-hidden="true"]')).toHaveLength(2)
    expect(skeleton.querySelectorAll('span')).toHaveLength(5)
  })

  it('ungrouped tags reserve only the chip row while loading', () => {
    render(
      <MemoryRouter>
        <TagChips isPending />
      </MemoryRouter>,
    )
    const skeleton = screen.getByTestId('tag-chips-skeleton')
    expect(skeleton.querySelectorAll('span')).toHaveLength(4)
  })

  it('offer-seeded details reserve credits and tags while their reads pend', () => {
    render(<RollResultDetails view={null} reason={null} showMetadata showTags metadataPending tagsPending />)
    expect(screen.getByTestId('roll-result-details-skeleton')).toBeInTheDocument()
    expect(screen.getByText('Loading comic details…')).toBeInTheDocument()
  })

  it('offer-seeded details render nothing once settled empty', () => {
    const { container } = render(
      <RollResultDetails view={null} reason={null} showMetadata={false} showTags={false} metadataPending={false} tagsPending={false} />,
    )
    expect(container).toBeEmptyDOMElement()
  })
})
