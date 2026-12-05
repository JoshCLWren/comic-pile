import { render, screen, fireEvent } from '@testing-library/react'
import { MemoryRouter } from 'react-router-dom'
import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest'

vi.mock('../hooks/useAmbientScenes', () => ({
  useAmbientScenes: vi.fn(),
}))

import { useAmbientScenes } from '../hooks/useAmbientScenes'
import AmbientCoverGallery from '../components/AmbientCoverGallery'

const mockUseAmbientScenes = vi.mocked(useAmbientScenes)

const scenes = {
  scenes: [
    {
      kind: 'creator',
      creator_key: 'creator:77',
      creator_name: 'Brian K Vaughan',
      average_rating: 4.5,
      rated_count: 12,
      coverage_note: null,
      issues: [
        {
          issue_id: 1,
          issue_number: '1',
          thread_id: 10,
          thread_title: 'Saga',
          effective_rating: 5.0,
          cover_image_url: 'https://comicvine.gamespot.com/a/uploads/original/0/1/1.jpg',
        },
        {
          issue_id: 2,
          issue_number: '2',
          thread_id: 10,
          thread_title: 'Saga',
          effective_rating: 4.0,
          cover_image_url: 'https://comicvine.gamespot.com/a/uploads/original/0/1/2.jpg',
        },
      ],
    },
    {
      kind: 'collection',
      creator_key: null,
      creator_name: null,
      average_rating: null,
      rated_count: 0,
      coverage_note: null,
      issues: [
        {
          issue_id: 3,
          issue_number: '1',
          thread_id: 11,
          thread_title: 'Paper Girls',
          effective_rating: null,
          cover_image_url: 'https://comicvine.gamespot.com/a/uploads/original/0/1/3.jpg',
        },
      ],
    },
  ],
}

describe('AmbientCoverGallery', () => {
  beforeEach(() => {
    vi.useFakeTimers()
    // SAFETY: partial query result is acceptable for this component test mock.
    mockUseAmbientScenes.mockReturnValue({ data: scenes, isError: false } as any)
  })
  afterEach(() => {
    vi.useRealTimers()
    vi.clearAllMocks()
  })

  it('renders creator scene with name, average, count, issue ratings and creator link', () => {
    render(<MemoryRouter><AmbientCoverGallery variant="strip" /></MemoryRouter>)
    expect(screen.getByText('Brian K Vaughan')).toBeInTheDocument()
    expect(screen.getByText(/Avg 4\.5\/5/)).toBeInTheDocument()
    expect(screen.getByText(/12 rated issues/)).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'Brian K Vaughan' })).toHaveAttribute('href', '/creators/creator%3A77')
    expect(screen.getByText('Saga #1')).toBeInTheDocument()
    expect(screen.getByText('Rated 5.0')).toBeInTheDocument()
  })

  it('rotates to next scene and shows mixed collection without fabricated rating', () => {
    render(<MemoryRouter><AmbientCoverGallery variant="strip" /></MemoryRouter>)
    fireEvent.click(screen.getByRole('button', { name: 'Next cover scene' }))
    expect(screen.getByText('A few covers from your library')).toBeInTheDocument()
    expect(screen.queryByText(/Avg/)).not.toBeInTheDocument()
    expect(screen.getByText('Paper Girls #1')).toBeInTheDocument()
    expect(screen.getByText('In your library')).toBeInTheDocument()
  })

  it('manual pause prevents auto rotation and does not auto-resume', () => {
    render(<MemoryRouter><AmbientCoverGallery variant="strip" /></MemoryRouter>)
    const pause = screen.getByRole('button', { name: 'Pause cover slideshow' })
    fireEvent.click(pause)
    expect(screen.getByRole('button', { name: 'Play cover slideshow' })).toHaveAttribute('aria-pressed', 'true')
    vi.advanceTimersByTime(20_000)
    // still on first scene
    expect(screen.getByText('Brian K Vaughan')).toBeInTheDocument()
  })

  it('renders nothing when there are no scenes', () => {
    // SAFETY: partial query result is acceptable for this component test mock.
    mockUseAmbientScenes.mockReturnValue({ data: { scenes: [] }, isError: false } as any)
    const { container } = render(<MemoryRouter><AmbientCoverGallery variant="strip" /></MemoryRouter>)
    expect(container).toBeEmptyDOMElement()
  })
})
