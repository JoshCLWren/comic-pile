import { fireEvent, render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router-dom'
import { ThreadPool } from '../pages/RollPage/components/ThreadPool'
import type { RollBootstrapThread } from '../types/rollBootstrap'

type ThreadPoolProps = Parameters<typeof ThreadPool>[0]

const mockPool: RollBootstrapThread[] = [
  {
    id: 1,
    title: 'The Amazing Spider-Man',
    issue_number: '1',
    route_labels: ['Main Story'],
  },
  {
    id: 2,
    title: 'Batman',
    issue_number: '1',
    route_labels: ['Main Story'],
  },
]

const baseProps: ThreadPoolProps = {
  pool: mockPool,
  dieSize: 20,
  isRatingView: false,
  selectedThreadId: null,
  snoozedThreads: [],
  snoozedExpanded: false,
  onThreadClick: () => {},
  onUnsnooze: () => {},
  onToggleSnoozed: () => {},
  onShuffle: () => {},
  unsnoozeIsPending: false,
  shuffleIsPending: false,
}

function renderPool(overrides: Partial<ThreadPoolProps> = {}) {
  return render(
    <MemoryRouter>
      <ThreadPool {...baseProps} {...overrides} />
    </MemoryRouter>,
  )
}

/** The retired board/gallery is replaced by a compact candidate picker (#6045). */
function openCandidates() {
  fireEvent.click(screen.getByTestId('roll-candidates-trigger'))
}

describe('ThreadPool Component', () => {
  it('renders no raw identifiers in die faces', () => {
    renderPool()
    openCandidates()

    const dieFaces = screen.getAllByRole('button', { name: /die face/i })
    expect(dieFaces.length).toBe(mockPool.length)

    dieFaces.forEach((element) => {
      expect(element).not.toHaveTextContent(/Thread \d+/i)
      expect(element).not.toHaveTextContent(/Issue \d+/i)
      expect(element).not.toHaveTextContent(/ComicVine #\d+/i)
    })
  })

  it('uses one vocabulary term and shows comic titles instead of IDs', () => {
    renderPool()
    openCandidates()

    const dieFaces = screen.getAllByRole('button', { name: /die face/i })
    dieFaces.forEach((element) => {
      const label = element.getAttribute('aria-label') || ''
      expect(label).toMatch(/connected to/i)
      expect(label).not.toMatch(/\broutes\b/i)
      // Cover-first presentation keeps the title in the accessible name
      // instead of repeating it as row text under the artwork (#5981).
      expect(label).toMatch(/The Amazing Spider-Man|Batman/)
      expect(element).not.toHaveTextContent(/Issue \d+/i)
    })
  })

  it('shows the eligibility section with a populated pool', () => {
    renderPool()
    openCandidates()

    expect(screen.getByText('2 in play')).toBeInTheDocument()
    expect(screen.getAllByRole('button', { name: /die face/i }).length).toBeGreaterThan(0)
  })

  it('keeps the whole-queue shuffle confirmation reachable without danger styling (#3261/#6045)', () => {
    renderPool()

    const shuffle = screen.getByRole('button', { name: /shuffle queue/i })
    expect(shuffle.className).not.toContain('var(--theme-danger)')
    expect(shuffle).toHaveAccessibleDescription(/randomizes the complete active queue/i)
  })

  it('never displays retired blocked, stale or out-of-pool diagnostic panels', () => {
    renderPool()
    openCandidates()

    expect(screen.getAllByRole('button', { name: /die face/i })).toHaveLength(2)
    for (const text of [
      /series waiting for earlier issues/i,
      /series you haven't opened recently/i,
      /series out of the roll pool/i,
      /load more/i,
    ]) {
      expect(screen.queryByText(text)).not.toBeInTheDocument()
    }
  })

  it('renders the empty-state when there is nothing to roll', () => {
    renderPool({ pool: [] })

    expect(screen.getByText(/Nothing to roll yet/i)).toBeInTheDocument()
  })

  it('renders each die face with its visible thread tags (#3425)', () => {
    renderPool({
      pool: [
        {
          id: 11,
          title: 'Amazing Spider-Man',
          route_labels: [],
          tags: [
            {
              id: 4,
              name: 'Physical',
              normalized_name: 'physical',
              scope: 'global',
              owner_user_id: null,
              color: '#3B82F6',
              created_at: '2024-01-01T00:00:00.000Z',
              updated_at: '2024-01-01T00:00:00.000Z',
            },
          ],
        },
        { id: 12, title: 'Batman', route_labels: [] },
      ],
    })

    openCandidates()
    // Tags stay attached to the candidate's accessible name; no permanent
    // board renders a text-only tag row beneath each cover (#6045).
    expect(
      screen.getByRole('button', {
        name: /Die face 1: Amazing Spider-Man, tagged Physical\. Open issue actions\./,
      }),
    ).toBeInTheDocument()
    expect(
      screen.getByRole('button', { name: /Die face 2: Batman\. Open issue actions\./ }),
    ).toBeInTheDocument()
  })

  it('announces die face tags to assistive technology', () => {
    renderPool({
      pool: [
        {
          id: 11,
          title: 'Amazing Spider-Man',
          route_labels: [],
          tags: [
            {
              id: 4,
              name: 'Physical',
              normalized_name: 'physical',
              scope: 'global',
              owner_user_id: null,
              color: '#3B82F6',
              created_at: '2024-01-01T00:00:00.000Z',
              updated_at: '2024-01-01T00:00:00.000Z',
            },
            {
              id: 5,
              name: 'Annual',
              normalized_name: 'annual',
              scope: 'private',
              owner_user_id: 7,
              color: '#DC2626',
              created_at: '2024-01-01T00:00:00.000Z',
              updated_at: '2024-01-01T00:00:00.000Z',
            },
          ],
        },
      ],
    })

    openCandidates()
    expect(
      screen.getByRole('button', {
        name: /Die face 1: Amazing Spider-Man, tagged Physical, Annual\. Open issue actions\./,
      }),
    ).toBeInTheDocument()
  })

  it('explains an all-blocked library instead of claiming the queue is empty', () => {
    renderPool({ pool: [], emptyPoolReason: 'all_blocked' })

    expect(screen.getByText(/series are waiting on earlier issues/i)).toBeInTheDocument()
    expect(screen.getByText(/blocked by an earlier issue/i)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Go to Queue' })).toBeInTheDocument()
    expect(screen.queryByText(/Nothing to roll yet/i)).not.toBeInTheDocument()
    expect(screen.queryByText(/reading queue is empty/i)).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /Add a Series/i })).not.toBeInTheDocument()
  })

  it('explains an all-completed library with an add-series action', () => {
    renderPool({ pool: [], emptyPoolReason: 'all_completed' })

    expect(screen.getByText(/every series is completed/i)).toBeInTheDocument()
    expect(screen.getByText(/read every issue in your queue/i)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: /Add a Series/i })).toBeInTheDocument()
    expect(screen.queryByText(/Nothing to roll yet/i)).not.toBeInTheDocument()
  })

  it('explains an all-out-of-pool library with a queue action', () => {
    renderPool({ pool: [], emptyPoolReason: 'all_out_of_pool' })

    expect(screen.getByText(/no series are in play/i)).toBeInTheDocument()
    expect(screen.getByText(/not in the active queue or are excluded/i)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Go to Queue' })).toBeInTheDocument()
    expect(screen.queryByText(/Nothing to roll yet/i)).not.toBeInTheDocument()
    expect(screen.queryByText(/series waiting for earlier issues/i)).not.toBeInTheDocument()
  })

  it('explains a library filtered out by Roll tag filters without claiming it is empty', () => {
    renderPool({ pool: [], emptyPoolReason: 'all_filtered_out' })

    expect(screen.getByText(/every series is filtered out/i)).toBeInTheDocument()
    expect(screen.getByText(/roll tag filters hide every in-play issue/i)).toBeInTheDocument()
    expect(screen.queryByText(/Nothing to roll yet/i)).not.toBeInTheDocument()
    expect(screen.queryByText(/reading queue is empty/i)).not.toBeInTheDocument()
  })

  it('keeps the true empty queue state for a library with no series', () => {
    renderPool({ pool: [], emptyPoolReason: 'no_series' })

    expect(screen.getByText(/Nothing to roll yet/i)).toBeInTheDocument()
    expect(screen.getByText(/reading queue is empty/i)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: /Add a Series/i })).toBeInTheDocument()
  })

  it('prefers a truthful empty-pool reason over the snoozed fallback', () => {
    renderPool({
      pool: [],
      emptyPoolReason: 'all_completed',
      snoozedThreads: [{ id: 2, title: 'Paused' }],
    })

    expect(screen.getByText(/every series is completed/i)).toBeInTheDocument()
    expect(screen.queryByText(/Every series is snoozed/i)).not.toBeInTheDocument()
  })
})
