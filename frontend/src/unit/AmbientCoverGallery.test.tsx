import { act, fireEvent, render, screen } from '@testing-library/react'
import type { ReactElement } from 'react'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { AmbientCoverGallery } from '../components/AmbientCoverGallery'
import type {
  CreatorShowcaseIssue,
  CreatorShowcaseResponse,
  CreatorShowcaseScene,
} from '../services/api-creators'

vi.mock('../hooks/useCreatorShowcase', () => ({
  useCreatorShowcase: () => ({ data: undefined, isError: false, isPending: false }),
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

function issue(
  issueId: number,
  title: string,
  rating: number,
  cover: string | null,
): CreatorShowcaseIssue {
  return {
    issue_id: issueId,
    issue_number: String(issueId),
    thread_id: issueId * 10,
    thread_title: title,
    effective_rating: rating,
    cover_url: cover,
  }
}

const CREATOR_A = 'creator:1'
const CREATOR_B = 'creator:2'

function scene(
  creatorKey: string,
  displayName: string,
  averageRating: number,
  ratingsCount: number,
  issues: CreatorShowcaseIssue[],
): CreatorShowcaseScene {
  return {
    canonical_creator_key: creatorKey,
    display_name: displayName,
    average_rating: averageRating,
    ratings_count: ratingsCount,
    coverage: COVERAGE,
    issues,
  }
}

const SCENE_A = scene(CREATOR_A, 'Grant Morrison', 8.4, 12, [
  issue(101, 'Batman', 9, 'https://comicvine.gamespot.com/a/uploads/original/1/cover-a.jpg'),
  issue(102, 'Animal Man', 8, 'https://comicvine.gamespot.com/a/uploads/original/1/cover-b.jpg'),
])

const SCENE_B = scene(CREATOR_B, 'Alan Moore', 7.2, 5, [
  issue(201, 'Swamp Thing', 9.5, 'https://comicvine.gamespot.com/a/uploads/original/2/cover-c.jpg'),
  issue(202, 'Watchmen', 8.5, 'https://comicvine.gamespot.com/a/uploads/original/2/cover-d.jpg'),
])

function makeShowcase(overrides: Partial<CreatorShowcaseResponse> = {}): CreatorShowcaseResponse {
  return {
    scenes: [SCENE_A, SCENE_B],
    fallback: { issues: [] },
    ...overrides,
  }
}

function renderGallery(element: ReactElement) {
  return render(<MemoryRouter>{element}</MemoryRouter>)
}

function stubMatchMedia({ reducedMotion = false }: { reducedMotion?: boolean } = {}) {
  vi.stubGlobal(
    'matchMedia',
    vi.fn((query: string) => ({
      matches: query.includes('prefers-reduced-motion') ? reducedMotion : false,
      media: query,
      onchange: null,
      addEventListener: () => undefined,
      removeEventListener: () => undefined,
      addListener: () => undefined,
      removeListener: () => undefined,
      dispatchEvent: () => false,
    })),
  )
}

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

describe('AmbientCoverGallery', () => {
  it('renders nothing when there is no showcase sample', () => {
    const { container } = renderGallery(
      <AmbientCoverGallery variant="strip" showcase={{ scenes: [], fallback: { issues: [] } }} />,
    )
    expect(container.firstChild).toBeNull()
  })

  it('renders nothing when the showcase is missing/failed (no data)', () => {
    const { container } = renderGallery(<AmbientCoverGallery variant="strip" showcase={null} />)
    expect(container.firstChild).toBeNull()
  })

  it('omits issues without cover URLs and falls back quietly when none remain', () => {
    const showcase = makeShowcase({
      scenes: [
        scene(CREATOR_A, 'No Covers', 7, 5, [issue(1, 'X', 7, null)]),
      ],
      fallback: { issues: [] },
    })
    const { container } = renderGallery(<AmbientCoverGallery variant="strip" showcase={showcase} />)
    expect(container.firstChild).toBeNull()
  })

  it('drops a cover from the exhibit after its image fails to load', () => {
    const single = makeShowcase({
      scenes: [
        scene(CREATOR_A, 'Grant Morrison', 8.4, 12, [
          issue(101, 'Batman', 9, 'https://comicvine.gamespot.com/a/uploads/original/1/cover-a.jpg'),
          issue(102, 'Animal Man', 8, 'https://comicvine.gamespot.com/a/uploads/original/1/cover-b.jpg'),
        ]),
      ],
    })
    const { container } = renderGallery(<AmbientCoverGallery variant="strip" showcase={single} />)

    const images = Array.from(container.querySelectorAll('img'))
    expect(images).toHaveLength(2)

    fireEvent.error(images[0])

    const remaining = Array.from(container.querySelectorAll('img'))
    expect(remaining).toHaveLength(1)
    expect(remaining[0]).toHaveAttribute('src', expect.stringContaining('cover-b.jpg'))
  })

  it('renders the strip foreground with creator link, average, rated count and controls', () => {
    renderGallery(<AmbientCoverGallery variant="strip" showcase={makeShowcase()} />)

    const link = screen.getByRole('link', { name: 'View creator Grant Morrison' })
    expect(link).toHaveAttribute('href', `/creators/${encodeURIComponent(CREATOR_A)}`)
    expect(screen.getByText(/Avg 8.4\/5/)).toBeInTheDocument()
    expect(screen.getByText(/12 rated/)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Previous creator' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Next creator' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Pause slideshow' })).toBeInTheDocument()
    expect(screen.getAllByText('Batman').length).toBeGreaterThan(0)
  })

  it('rotates whole creator exhibits with Next/Previous and swaps every exhibit detail together', () => {
    renderGallery(<AmbientCoverGallery variant="strip" showcase={makeShowcase()} />)

    expect(screen.getByRole('link', { name: 'View creator Grant Morrison' })).toBeInTheDocument()
    expect(screen.getByText(/Avg 8.4\/5/)).toBeInTheDocument()
    expect(screen.getByText(/12 rated/)).toBeInTheDocument()
    expect(screen.getByText('Batman')).toBeInTheDocument()
    expect(screen.queryByText('Swamp Thing')).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Next creator' }))

    expect(screen.getByRole('link', { name: 'View creator Alan Moore' })).toBeInTheDocument()
    expect(screen.getByText(/Avg 7.2\/5/)).toBeInTheDocument()
    expect(screen.getByText(/5 rated/)).toBeInTheDocument()
    expect(screen.getByText('Swamp Thing')).toBeInTheDocument()
    expect(screen.queryByText('Batman')).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Previous creator' }))

    expect(screen.getByRole('link', { name: 'View creator Grant Morrison' })).toBeInTheDocument()
    expect(screen.getByText(/Avg 8.4\/5/)).toBeInTheDocument()
    expect(screen.getByText('Batman')).toBeInTheDocument()
    expect(screen.queryByText('Swamp Thing')).not.toBeInTheDocument()
  })

  it('auto-advances one creator after the interval without another metadata request', () => {
    vi.useFakeTimers()
    const fetchSpy = vi.fn()
    vi.stubGlobal('fetch', fetchSpy)
    renderGallery(<AmbientCoverGallery variant="strip" showcase={makeShowcase()} />)

    expect(screen.getByRole('link', { name: 'View creator Grant Morrison' })).toBeInTheDocument()

    act(() => {
      vi.advanceTimersByTime(13000)
    })

    expect(screen.getByRole('link', { name: 'View creator Alan Moore' })).toBeInTheDocument()
    expect(screen.getByText(/Avg 7.2\/5/)).toBeInTheDocument()
    expect(fetchSpy).not.toHaveBeenCalled()
  })

  it('does not advance under reduced motion until the reader asks for the next creator', () => {
    vi.useFakeTimers()
    stubMatchMedia({ reducedMotion: true })
    renderGallery(<AmbientCoverGallery variant="strip" showcase={makeShowcase()} />)

    act(() => {
      vi.advanceTimersByTime(60000)
    })
    expect(screen.getByRole('link', { name: 'View creator Grant Morrison' })).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Next creator' }))
    expect(screen.getByRole('link', { name: 'View creator Alan Moore' })).toBeInTheDocument()
  })

  it('does not offer rotation or run a timer for a single eligible creator', () => {
    vi.useFakeTimers()
    const single = makeShowcase({ scenes: [SCENE_A] })
    renderGallery(<AmbientCoverGallery variant="strip" showcase={single} />)

    expect(screen.queryByRole('button', { name: 'Next creator' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Previous creator' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /slideshow/ })).not.toBeInTheDocument()

    act(() => {
      vi.advanceTimersByTime(60000)
    })
    expect(screen.getByRole('link', { name: 'View creator Grant Morrison' })).toBeInTheDocument()
  })

  it('renders an unranked fallback without creator rotation controls', () => {
    const fallbackOnly = makeShowcase({
      scenes: [],
      fallback: {
        issues: [
          issue(301, 'Saga', 8.8, 'https://comicvine.gamespot.com/a/uploads/original/3/cover-e.jpg'),
        ],
      },
    })
    renderGallery(<AmbientCoverGallery variant="strip" showcase={fallbackOnly} />)

    expect(screen.getByText('From your collection')).toBeInTheDocument()
    expect(screen.queryByRole('link')).not.toBeInTheDocument()
    expect(screen.queryByRole('button')).not.toBeInTheDocument()
    expect(screen.getByText('Saga')).toBeInTheDocument()
  })

  it('counts focus entering the gallery once, not internal focus transfers', () => {
    renderGallery(<AmbientCoverGallery variant="strip" showcase={makeShowcase()} />)

    const gallery = screen.getByLabelText('Creator showcase')
    const next = screen.getByRole('button', { name: 'Next creator' })

    fireEvent.focusIn(gallery, { relatedTarget: null })
    expect(screen.getByRole('button', { name: 'Play slideshow' })).toBeInTheDocument()

    fireEvent.focusIn(next, { relatedTarget: gallery })
    expect(screen.getByRole('button', { name: 'Play slideshow' })).toBeInTheDocument()

    fireEvent.focusOut(gallery, { relatedTarget: null })
    expect(screen.getByRole('button', { name: 'Pause slideshow' })).toBeInTheDocument()
  })

  it('renders the mosaic with aria-hidden art and accessible controls', () => {
    renderGallery(<AmbientCoverGallery variant="mosaic" showcase={makeShowcase()} />)

    expect(screen.getByLabelText('Creator showcase')).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'View creator Grant Morrison' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Previous creator' })).toBeInTheDocument()
    // art grid is aria-hidden
    const hidden = document.querySelectorAll('[aria-hidden="true"]')
    expect(hidden.length).toBeGreaterThan(0)
  })
})
