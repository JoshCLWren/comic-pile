import { fireEvent, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { AmbientCoverGallery } from '../components/AmbientCoverGallery'
import type { CreatorShowcaseResponse } from '../services/api-creators'

vi.mock('../hooks/useCreatorShowcase', () => ({
  useCreatorShowcase: () => ({ data: undefined, isError: false, isPending: false }),
}))

const slideshowSpies = vi.hoisted(() => ({
  next: vi.fn(),
  previous: vi.fn(),
  togglePlayPause: vi.fn(),
  onInteractionStart: vi.fn(),
  onInteractionEnd: vi.fn(),
}))

vi.mock('../hooks/useShowcaseSlideshow', () => ({
  useShowcaseSlideshow: ({ count }: { count: number }) => ({
    index: 0,
    isPlaying: count > 1,
    isExplicitlyPaused: false,
    ...slideshowSpies,
  }),
}))

const COVERAGE = {
  rated_issues_total: 12,
  rated_issues_with_creator_metadata: 12,
  ratings_complete: true,
  read_unrated_issues_total: 0,
  read_unrated_issues_with_creator_metadata: 0,
  read_unrated_complete: true,
  unread_issues_total: 0,
  unread_issues_with_creator_metadata: 0,
  upcoming_complete: true,
}

function makeShowcase(overrides: Partial<CreatorShowcaseResponse> = {}): CreatorShowcaseResponse {
  return {
    scenes: [
      {
        canonical_creator_key: 'creator:1',
        display_name: 'Grant Morrison',
        average_rating: 8.4,
        ratings_count: 12,
        coverage: COVERAGE,
        issues: [
          {
            issue_id: 101,
            issue_number: '1',
            thread_id: 10,
            thread_title: 'Batman',
            effective_rating: 9,
            cover_url: 'https://comicvine.gamespot.com/a/uploads/original/1/cover-a.jpg',
          },
          {
            issue_id: 102,
            issue_number: '2',
            thread_id: 10,
            thread_title: 'Batman',
            effective_rating: 8,
            cover_url: 'https://comicvine.gamespot.com/a/uploads/original/1/cover-b.jpg',
          },
        ],
      },
    ],
    fallback: { issues: [] },
    ...overrides,
  }
}

describe('AmbientCoverGallery', () => {
  beforeEach(() => {
    for (const spy of Object.values(slideshowSpies)) spy.mockClear()
  })

  it('renders nothing when there is no showcase sample', () => {
    const { container } = render(<AmbientCoverGallery variant="strip" showcase={{ scenes: [], fallback: { issues: [] } }} />)
    expect(container.firstChild).toBeNull()
  })

  it('renders nothing when the showcase is missing/failed (no data)', () => {
    const { container } = render(<AmbientCoverGallery variant="strip" showcase={null} />)
    expect(container.firstChild).toBeNull()
  })

  it('omits issues without cover URLs and falls back quietly when none remain', () => {
    const showcase = makeShowcase({
      scenes: [
        {
          canonical_creator_key: 'creator:1',
          display_name: 'No Covers',
          average_rating: 7,
          ratings_count: 5,
          coverage: COVERAGE,
          issues: [
            { issue_id: 1, issue_number: '1', thread_id: 1, thread_title: 'X', effective_rating: 7, cover_url: null },
          ],
        },
      ],
      fallback: { issues: [] },
    })
    const { container } = render(<AmbientCoverGallery variant="strip" showcase={showcase} />)
    expect(container.firstChild).toBeNull()
  })

  it('drops a cover from the sample after its image fails to load', () => {
    const { container } = render(<AmbientCoverGallery variant="strip" showcase={makeShowcase()} />)

    const images = Array.from(container.querySelectorAll('img'))
    expect(images).toHaveLength(2)

    fireEvent.error(images[0])

    const remaining = Array.from(container.querySelectorAll('img'))
    expect(remaining).toHaveLength(1)
    expect(remaining[0]).toHaveAttribute('src', expect.stringContaining('cover-b.jpg'))
  })

  it('counts focus entering the gallery once, not internal focus transfers', async () => {
    const user = userEvent.setup()
    render(<AmbientCoverGallery variant="strip" showcase={makeShowcase()} />)

    await user.tab() // Previous cover
    expect(slideshowSpies.onInteractionStart).toHaveBeenCalledTimes(1)

    await user.tab() // Play
    await user.tab() // Next
    expect(slideshowSpies.onInteractionStart).toHaveBeenCalledTimes(1)

    await user.tab() // leaves the gallery
    expect(slideshowSpies.onInteractionEnd).toHaveBeenCalledTimes(1)
  })

  it('renders the strip foreground with scene title, average, count and controls', () => {
    render(<AmbientCoverGallery variant="strip" showcase={makeShowcase()} />)

    expect(screen.getByText('Grant Morrison')).toBeInTheDocument()
    expect(screen.getByText(/Avg 8.4/)).toBeInTheDocument()
    expect(screen.getByText(/12 rated/)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Previous cover' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Next cover' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Pause slideshow' })).toBeInTheDocument()
    expect(screen.getAllByText('Batman').length).toBeGreaterThan(0)
  })

  it('renders the mosaic with aria-hidden art and accessible controls', () => {
    render(<AmbientCoverGallery variant="mosaic" showcase={makeShowcase()} />)

    expect(screen.getByLabelText('Creator showcase')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Previous cover' })).toBeInTheDocument()
    // art grid is aria-hidden
    const hidden = document.querySelectorAll('[aria-hidden="true"]')
    expect(hidden.length).toBeGreaterThan(0)
  })
})
