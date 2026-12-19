import { act, fireEvent, render, screen } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { AmbientCoverGallery } from '../components/AmbientCoverGallery'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { CreatorShowcaseResponse } from '../services/api-creators'
import api from '../services/api'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'

const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger

class FakeMediaQueryList extends EventTarget implements MediaQueryList {
  onchange: MediaQueryList['onchange'] = null
  constructor(
    public matches: boolean,
    readonly media: string,
  ) {
    super()
  }
  addListener(): void {}
  removeListener(): void {}
  dispatch(next: boolean): void {
    this.matches = next
    this.dispatchEvent(new Event('change'))
  }
}

function mockMatchMedia(matches: boolean) {
  vi.stubGlobal(
    'matchMedia',
    vi.fn((query: string) => new FakeMediaQueryList(matches, query)),
  )
}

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
  credited_roles: ['writer'],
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
  credited_roles: ['writer'],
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

function makeShowcase(
  scenes = [SCENE_A, SCENE_B],
  fallback: CreatorShowcaseResponse['fallback'] = { issues: [] },
): CreatorShowcaseResponse {
  return { scenes, fallback }
}

function renderGallery(showcase: CreatorShowcaseResponse, variant: 'strip' | 'mosaic' = 'strip') {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <AmbientCoverGallery variant={variant} showcase={showcase} />
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

describe('AmbientCoverGallery creator rotation', () => {
  beforeEach(() => {
    vi.useFakeTimers()
    mockMatchMedia(false)
    ledger = installNetworkLedger(api)
  })

  afterEach(() => {
    vi.useRealTimers()
    vi.unstubAllGlobals()
    // An injected showcase replaces the bounded read, so the gallery sends nothing.
    expect(ledger.requests()).toEqual([])
    api.defaults.adapter = originalAdapter
  })

  it('switches the whole exhibit between creators on Next and Previous', () => {
    renderGallery(makeShowcase())

    expect(screen.getByRole('link', { name: 'Grant Morrison' })).toHaveAttribute(
      'href',
      '/creators/creator%3A1',
    )
    expect(screen.getByText(/Avg 8.4/)).toBeInTheDocument()
    expect(screen.getByText(/12 rated/)).toBeInTheDocument()
    expect(screen.getAllByText('Batman')).toHaveLength(2)
    expect(screen.getByText(/Issue #1 · Rated 9.0/)).toBeInTheDocument()
    expect(screen.queryByText('Animal Man')).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Next creator' }))

    expect(screen.getByRole('link', { name: 'Jeff Lemire' })).toHaveAttribute(
      'href',
      '/creators/creator%3A2',
    )
    expect(screen.getByText(/Avg 7.1/)).toBeInTheDocument()
    expect(screen.getByText(/20 rated/)).toBeInTheDocument()
    expect(screen.getByText('Animal Man')).toBeInTheDocument()
    expect(screen.getByText(/Issue #5 · Rated 7.5/)).toBeInTheDocument()
    expect(screen.queryByText('Batman')).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Previous creator' }))

    expect(screen.getByRole('link', { name: 'Grant Morrison' })).toBeInTheDocument()
    expect(screen.queryByText('Animal Man')).not.toBeInTheDocument()
  })

  it('advances the creator exhibit on the slideshow interval', () => {
    renderGallery(makeShowcase())

    expect(screen.getByRole('link', { name: 'Grant Morrison' })).toBeInTheDocument()

    act(() => {
      vi.advanceTimersByTime(13000)
    })

    expect(screen.getByRole('link', { name: 'Jeff Lemire' })).toBeInTheDocument()
    expect(screen.queryByRole('link', { name: 'Grant Morrison' })).not.toBeInTheDocument()
  })

  it('does not advance on the interval under reduced motion, but manual Next still switches', () => {
    mockMatchMedia(true)
    renderGallery(makeShowcase())

    act(() => {
      vi.advanceTimersByTime(30000)
    })
    expect(screen.getByRole('link', { name: 'Grant Morrison' })).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Next creator' }))
    expect(screen.getByRole('link', { name: 'Jeff Lemire' })).toBeInTheDocument()
  })

  it('runs no rotation controls or timer for a single creator exhibit', () => {
    renderGallery(makeShowcase([SCENE_A]))

    expect(screen.getByRole('link', { name: 'Grant Morrison' })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Previous creator' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Next creator' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /slideshow/ })).not.toBeInTheDocument()

    act(() => {
      vi.advanceTimersByTime(30000)
    })
    expect(screen.getByRole('link', { name: 'Grant Morrison' })).toBeInTheDocument()
  })

  it('treats the mixed fallback as a single non-creator exhibit', () => {
    renderGallery(
      makeShowcase([], {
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
      }),
    )

    expect(screen.getByText('From your collection')).toBeInTheDocument()
    expect(screen.queryByRole('link')).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Next creator' })).not.toBeInTheDocument()

    act(() => {
      vi.advanceTimersByTime(30000)
    })
    expect(screen.getByText('From your collection')).toBeInTheDocument()
  })

  it('keeps the same creator exhibit in the mosaic composition', () => {
    renderGallery(makeShowcase(), 'mosaic')

    expect(screen.getByRole('link', { name: 'Grant Morrison' })).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Next creator' }))

    expect(screen.getByRole('link', { name: 'Jeff Lemire' })).toBeInTheDocument()
    expect(screen.getByText(/Avg 7.1/)).toBeInTheDocument()
  })
})
