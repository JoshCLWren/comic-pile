import { fireEvent, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import type { ReactElement } from 'react'
import { MemoryRouter } from 'react-router-dom'
import { describe, expect, it } from 'vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { AmbientCoverGallery } from '../components/AmbientCoverGallery'
import { AuthContext } from '../contexts/AuthContext'
import type { CreatorShowcaseResponse } from '../services/api-creators'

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

const SCENE_A = {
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
}

const SCENE_B = {
  canonical_creator_key: 'creator:2',
  display_name: 'Jeff Lemire',
  average_rating: 7.1,
  ratings_count: 20,
  coverage: COVERAGE,
  issues: [
    {
      issue_id: 201,
      issue_number: '5',
      thread_id: 20,
      thread_title: 'Animal Man',
      effective_rating: 7.5,
      cover_url: 'https://comicvine.gamespot.com/a/uploads/original/2/cover-c.jpg',
    },
  ],
}

function makeShowcase(overrides: Partial<CreatorShowcaseResponse> = {}): CreatorShowcaseResponse {
  return {
    scenes: [SCENE_A, SCENE_B],
    fallback: { issues: [] },
    ...overrides,
  }
}

function renderGallery(element: ReactElement) {
  return render(
    <QueryClientProvider client={new QueryClient()}>
      <MemoryRouter>{element}</MemoryRouter>
    </QueryClientProvider>,
  )
}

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
    const { container } = renderGallery(<AmbientCoverGallery variant="strip" showcase={showcase} />)
    expect(container.firstChild).toBeNull()
  })

  it('drops a cover from the sample after its image fails to load', () => {
    const { container } = renderGallery(<AmbientCoverGallery variant="strip" showcase={makeShowcase()} />)

    const images = Array.from(container.querySelectorAll('img'))
    expect(images).toHaveLength(2)

    fireEvent.error(images[0])

    const remaining = Array.from(container.querySelectorAll('img'))
    expect(remaining).toHaveLength(1)
    expect(remaining[0]).toHaveAttribute('src', expect.stringContaining('cover-b.jpg'))
  })

  it('pauses rotation while tabbing through the gallery and resumes on exit', async () => {
    const user = userEvent.setup()
    renderGallery(<AmbientCoverGallery variant="strip" showcase={makeShowcase()} />)

    expect(screen.getByRole('button', { name: 'Pause slideshow' })).toBeInTheDocument()
    await user.tab() // creator link
    expect(screen.getByRole('link', { name: 'Grant Morrison' })).toHaveFocus()
    expect(screen.getByRole('button', { name: 'Play slideshow' })).toBeInTheDocument()

    await user.tab() // Previous creator
    await user.tab() // Play
    await user.tab() // Next creator
    expect(screen.getByRole('button', { name: 'Next creator' })).toHaveFocus()
    expect(screen.getByRole('button', { name: 'Play slideshow' })).toBeInTheDocument()

    await user.tab() // leaves the gallery
    expect(screen.getByRole('button', { name: 'Pause slideshow' })).toBeInTheDocument()
  })

  it('renders the strip foreground with scene title, average, count and controls', () => {
    renderGallery(<AmbientCoverGallery variant="strip" showcase={makeShowcase()} />)

    expect(screen.getByRole('link', { name: 'Grant Morrison' })).toBeInTheDocument()
    expect(screen.getByText(/Avg 8.4/)).toBeInTheDocument()
    expect(screen.getByText(/12 rated/)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Previous creator' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Next creator' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Pause slideshow' })).toBeInTheDocument()
    expect(screen.getAllByText('Batman').length).toBeGreaterThan(0)
  })

  it('renders no rotation controls for a single creator exhibit', () => {
    renderGallery(
      <AmbientCoverGallery variant="strip" showcase={makeShowcase({ scenes: [SCENE_A] })} />,
    )

    expect(screen.queryByRole('button', { name: 'Previous creator' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Next creator' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /slideshow/ })).not.toBeInTheDocument()
  })

  it('renders the mixed fallback without a creator link or rotation controls', () => {
    renderGallery(
      <AmbientCoverGallery
        variant="strip"
        showcase={makeShowcase({
          scenes: [],
          fallback: {
            issues: [
              {
                issue_id: 301,
                issue_number: '3',
                thread_id: 30,
                thread_title: 'Swamp Thing',
                effective_rating: null,
                cover_url: 'https://comicvine.gamespot.com/a/uploads/original/3/cover-d.jpg',
              },
            ],
          },
        })}
      />,
    )

    expect(screen.getByText('From your collection')).toBeInTheDocument()
    expect(screen.queryByRole('link')).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Next creator' })).not.toBeInTheDocument()
  })

  it.each(['strip', 'mosaic'] as const)(
    'marks every %s ambient cover lazy and low priority',
    (variant) => {
      const { container } = renderGallery(
        <AmbientCoverGallery variant={variant} showcase={makeShowcase()} />,
      )
      const images = Array.from(container.querySelectorAll('img'))
      expect(images.length).toBeGreaterThan(0)
      for (const image of images) {
        expect(image).toHaveAttribute('loading', 'lazy')
        expect(image).toHaveAttribute('fetchpriority', 'low')
      }
    },
  )


  it('renders wall canvas from auth context when ownerId prop is not provided', () => {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    render(
      <QueryClientProvider client={client}>
        <AuthContext.Provider value={{
          authState: { status: 'authenticated', isLoading: false, user: { id: 42, username: 'reader', email: 'r@example.com', is_admin: false }, error: null, retryCount: 0, lastRetryAt: null },
          isAuthenticated: true,
          isLoading: false,
          user: { id: 42, username: 'reader', email: 'r@example.com', is_admin: false },
          login: async () => {},
          logout: () => {},
          revalidateSession: async () => {},
          recoverSession: async () => {},
          retryAuth: async () => {},
          clearAuthError: () => {},
        }}>
          <MemoryRouter>
            <AmbientCoverGallery variant="wall" showcase={makeShowcase()} />
          </MemoryRouter>
        </AuthContext.Provider>
      </QueryClientProvider>,
    )

    // Wall renders the shared canvas container (canvas renders null without measured size, but section mounts)
    expect(screen.getByTestId('creator-showcase-wall')).toBeInTheDocument()
    expect(screen.getByTestId('creator-showcase-meta')).toHaveTextContent('Grant Morrison')
  })
  it('renders the mosaic with aria-hidden art and accessible controls', () => {
    renderGallery(<AmbientCoverGallery variant="mosaic" showcase={makeShowcase()} />)

    expect(screen.getByLabelText('Creator showcase')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Previous creator' })).toBeInTheDocument()
    // art grid is aria-hidden
    const hidden = document.querySelectorAll('[aria-hidden="true"]')
    expect(hidden.length).toBeGreaterThan(0)
  })
})
