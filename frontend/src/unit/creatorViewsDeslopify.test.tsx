import { render, screen } from '../test/renderWithQueryClient'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import CreatorsPage from '../pages/CreatorsPage'
import CreatorDetailPage from '../pages/CreatorDetailPage'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import type { CreatorComparisonResponse } from '../types/index'

let transport: ReadingListTransport
let detailFails = false
let comparisonData: CreatorComparisonResponse | undefined

const COVERAGE = {
  rated_issues_total: 2,
  rated_issues_with_creator_metadata: 2,
  ratings_complete: true,
  read_unrated_issues_total: 0,
  read_unrated_issues_with_creator_metadata: 0,
  read_unrated_complete: true,
  unread_issues_total: 0,
  unread_issues_with_creator_metadata: 0,
  upcoming_complete: true,
}

const DETAIL_RESPONSE = {
  summary: {
    canonical_creator_key: 'creator:7',
    display_name: 'Test Creator',
    normalized_roles: ['writer'],
    average_rating: 4.5,
    ratings_count: 2,
    read_unrated_count: 0,
    upcoming_count: 0,
  },
  coverage: COVERAGE,
  role_stats: [],
  rating_distribution: null,
  insights: null,
  series_groups: [],
  series_groups_total: 0,
  series_groups_complete: true,
  rated_issues: [],
  rated_population_scope: 'headline_roles_only',
  headline_roles: [],
  read_unrated_issues: [],
  upcoming_issues: [],
  next_cursor: null,
}


function renderAt(path: string, routePath: string, element: React.ReactNode) {
  return render(
    <MemoryRouter initialEntries={[path]}>
      <Routes>
        <Route path={routePath} element={element} />
      </Routes>
    </MemoryRouter>,
  )
}

beforeEach(() => {
  detailFails = false
  comparisonData = undefined
  transport = installReadingListTransport({
    'GET /api/v2/creators': () => ({
      data: { items: [], total: 0, limit: 20, offset: 0, coverage: COVERAGE },
    }),
    'GET /api/v2/creators/creator%3A7': () =>
      (detailFails ? { status: 500, data: { detail: 'down' } } : { data: DETAIL_RESPONSE }),
    'GET /api/v2/creators/compare': () => ({ data: comparisonData }),
  })
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  expect(unhandled).toEqual([])
})

describe('creator views keep the eyebrow motif for real status/category labels (#6370)', () => {
  it('leads the directory with its h1 instead of a redundant section label', async () => {
    renderAt('/creators', '/creators', <CreatorsPage />)

    const heading = await screen.findByRole('heading', { level: 1, name: 'Creators you rated' })
    expect(heading.parentElement?.firstElementChild).toBe(heading)
    expect(heading.className).not.toMatch(/uppercase|tracking-/)
    expect(await screen.findByText('Explore the people behind your comics.')).toBeInTheDocument()
  })

  it('keeps the personal-average label as ordinary stat text and leads error states with the heading', async () => {
    renderAt('/creators/creator%3A7', '/creators/:creatorKey', <CreatorDetailPage />)

    const label = await screen.findByText('Your average')
    expect(label.className).not.toMatch(/uppercase|tracking-|text-\[10px\]/)
    expect(screen.getByLabelText('Average rating 4.5 out of 5 from 2 ratings')).toBeInTheDocument()
  })

  it('leads failed detail states with the heading alone', async () => {
    detailFails = true
    renderAt('/creators/creator%3A7', '/creators/:creatorKey', <CreatorDetailPage />)

    const heading = await screen.findByRole('heading', { name: 'Could not load creator' }, { timeout: 5000 })
    expect(heading.parentElement?.firstElementChild).toBe(heading)
  })
})
