import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import { affinityInsufficientHistory } from './affinityFixtures'
import type { ComicVineIssueIntelligence } from '../services/api-comicvine'
import type { ReactNode } from 'react'
import type { RatingThread } from '../pages/RollPage/types'

import { ComicPillar } from '../pages/RollPage/components/ComicPillar'

let transport: ReadingListTransport

interface ServedIdentity {
  issue_id?: number
  thread_id?: number
  thread_title?: string
  has_confirmed_identity: boolean
  comicvine_issue_id: string | null
  confirmed_mappings: Array<{ comicvine_id: number | string; status?: string; confidence?: number | null }>
  candidate_mappings: Array<{ comicvine_id: number | string }>
  has_unresolved: boolean
}

let servedIdentity: ServedIdentity
let servedIntelligence: ComicVineIssueIntelligence | null

beforeEach(() => {
  servedIntelligence = null
  transport = installReadingListTransport({
    'GET /api/v2/comicvine/issues/77/identity': () => ({ data: servedIdentity }),
    'GET /api/v2/issues/77/comicvine': () => ({ data: servedIntelligence }),
    'GET /api/v2/issues/77/affinity': () => ({ data: affinityInsufficientHistory(77) }),
    'GET /api/v2/comicvine/search/series': () => ({
      data: { query: '', results: [mockSeries], total_available: 1 },
    }),
    'GET /api/v2/comicvine/series/42/issues': () => ({
      data: { comicvine_volume_id: 42, series_name: 'Stormwatch', issues: [mockIssue] },
    }),
    'GET /api/v2/tags': () => ({ data: { tags: [] } }),
    'GET /api/v2/tags/effective/issues/77': () => ({
      data: { target_type: 'Issue', target_id: 77, direct_tags: [], effective_tags: [] },
    }),
    'GET /api/v2/tags/effective/threads/7': () => ({
      data: { target_type: 'Thread', target_id: 7, direct_tags: [], effective_tags: [] },
    }),
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
    'POST /api/v2/seriesMappings:preview': () => ({
      data: {
        preview_token: 'tok',
        scope: {
          status: 'available',
          scope_key: 'k',
          origin_issue_id: 77,
          series_label: 'Stormwatch',
          basis: null,
        },
        provider_series: {
          id: '42',
          name: 'Stormwatch',
          publisher: 'WildStorm',
          start_year: 1993,
          count_of_issues: 12,
          site_detail_url: null,
          image: null,
        },
        counts: {
          already_confirmed: 0,
          safe_exact_match: 1,
          needs_review_ambiguous: 0,
          needs_review_conflict: 0,
          unresolved: 0,
          excluded_special: 0,
        },
        rows: [{
          row_id: 'row-77',
          issue_id: 77,
          issue_number: '1',
          title: 'The Dark Side',
          classification: 'safe_exact_match',
          thread_id: 7,
          thread_title: 'Stormwatch Vol. 1',
          current_mapping_status: null,
          proposed_mapping: true,
          default_selected: true,
          reason: null,
        }],
        issued_at: 1,
        expires_at: null,
      },
    }),
    'POST /api/v2/series-mapping-commits': () => ({
      data: {
        idempotency_key: 'k',
        confirmed_issue_ids: [77],
        already_confirmed_issue_ids: [],
        needs_review_issue_ids: [],
        hydration_queued_issue_ids: [],
        series_mapping: {
          provider: 'comicvine',
          external_id: '42',
          status: 'confirmed',
          evidence_source: 'queue',
        },
      },
    }),
    'GET /api/v2/threads/7/issues': () => ({
      data: {
        issues: [{ id: 77, thread_id: 7, issue_number: '1', status: 'unread', read_at: null, created_at: 'now' }],
        next_page_token: null,
        total_count: 1,
        page_size: 100,
      },
    }),
  })
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  expect(unhandled).toEqual([])
})

const linkedThread: RatingThread = {
  id: 7,
  title: 'Stormwatch Vol. 1',
  issues_remaining: 5,
  queue_position: 1,
  total_issues: 12,
  reading_progress: '58.33',
  issue_id: 77,
  issue_number: '43',
  next_issue_id: 77,
  next_issue_number: '43',
  last_rolled_result: null,
}

const unlinkedThread: RatingThread = { ...linkedThread, id: 0 }

const mockSeries = {
  comicvine_volume_id: 42,
  name: 'Stormwatch',
  publisher: 'WildStorm',
  start_year: 1993,
  issue_count: 12,
  site_detail_url: null,
  image_url: null,
}

const mockIssue = {
  comicvine_issue_id: 36956,
  issue_number: '1',
  name: 'The Dark Side',
  cover_date: '1993-01-01',
  store_date: null,
  image_url: null,
  site_detail_url: null,
}

function renderPillar(thread: RatingThread = linkedThread) {
  return render(
    <ComicPillar activeRatingThread={thread} onRefreshThread={vi.fn()} />,
  )
}

async function openCorrections(): Promise<HTMLElement> {
  const trigger = await screen.findByRole('button', { name: 'Comic corrections' })
  fireEvent.click(trigger)
  return screen.findByRole('menu')
}

describe('Roll correction controls move behind a quiet overflow menu (#3008)', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    // Each test must start with an incomplete series again
    // (greptile PRRT_kwDOQxSQh86v_K9t); servedIntelligence resets above.
  })

  it('keeps mapping visible and collapses occasional corrections behind overflow (#4450, #3008)', async () => {
    servedIdentity = ({
      has_confirmed_identity: true,
      comicvine_issue_id: null,
      confirmed_mappings: [{ comicvine_id: 36956 }],
      candidate_mappings: [],
      has_unresolved: false,
    })

    renderPillar()

    const controls = await screen.findByTestId('comic-header-controls')
    await waitFor(() => expect(controls.textContent).toContain('Mapped'))

    // Mapping is a first-class visible action (never ellipsis-only), while the
    // occasional correction tools stay behind the quiet overflow trigger.
    expect(within(controls).getByRole('button', { name: /Change ComicVine mapping/i })).toBeInTheDocument()
    expect(within(controls).queryByRole('button', { name: 'Fix issue number' })).toBeNull()
    expect(within(controls).queryByRole('menuitem')).toBeNull()

    const trigger = within(controls).getByRole('button', { name: 'Comic corrections' })
    expect(trigger).toHaveAttribute('aria-haspopup', 'menu')
    expect(trigger.textContent).toContain('⋯')
  })

  it('keeps the correction region visually quieter than the title hierarchy', async () => {
    servedIdentity = ({
      has_confirmed_identity: true,
      comicvine_issue_id: null,
      confirmed_mappings: [{ comicvine_id: 36956 }],
      candidate_mappings: [],
      has_unresolved: false,
    })

    renderPillar()

    const title = await screen.findByTestId('comic-header-title')
    const controls = screen.getByTestId('comic-header-controls')
    const status = await screen.findByTestId('comic-mapping-status')
    const trigger = within(controls).getByRole('button', { name: 'Comic corrections' })

    // The title keeps the page-level treatment...
    expect(title.className).toContain('text-xl')
    expect(title.className).toContain('font-black')

    // ...while correction affordances stay at metadata scale, ride a semantic
    // theme role instead of a raw palette color, and never carry a
    // primary-action fill that would compete with Mark read & save.
    expect(status.className).toContain('text-[11px]')
    expect(status.className).toContain('font-semibold')
    expect(status.className).not.toContain('uppercase')
    expect(status.className).toContain('var(--theme-comic-accent)')
    expect(status.className).not.toMatch(/green-|amber-|stone-\d/)
    expect(status.className).not.toContain('bg-[var(--theme-comic-accent)]')
    expect(trigger.className).toContain('var(--theme-text-dim)')
    expect(trigger.className).not.toContain('bg-[var(--theme-comic-accent)]')

    // The old amber "Find ComicVine match" fill is gone; nothing in the region
    // paints a solid primary action surface.
    expect(controls.className).not.toContain('bg-amber-500')
  })

  it('keeps mapping status discoverable without opening an edit flow', async () => {
    servedIdentity = ({
      has_confirmed_identity: true,
      comicvine_issue_id: null,
      confirmed_mappings: [{ comicvine_id: 36956 }],
      candidate_mappings: [],
      has_unresolved: false,
    })

    renderPillar()

    const status = await screen.findByTestId('comic-mapping-status')
    // The identity GET resolves after the first render; wait for the mapped
    // projection before asserting the visible status.
    await waitFor(() =>
      expect(status).toHaveAttribute('data-mapping-status', 'linked'),
    )
    expect(status).toHaveTextContent('Mapped')
    expect(screen.queryByRole('dialog')).toBeNull()
  })

  it('reports an unconfirmed mapping as a readable status instead of a loud button', async () => {
    servedIdentity = ({
      has_confirmed_identity: false,
      comicvine_issue_id: null,
      confirmed_mappings: [],
      candidate_mappings: [],
      has_unresolved: false,
    })

    renderPillar()

    const status = await screen.findByTestId('comic-mapping-status')
    expect(status).toHaveAttribute('data-mapping-status', 'unlinked')
    expect(status).toHaveTextContent('Not mapped')
    expect(screen.queryByRole('button', { name: 'Find ComicVine match' })).toBeNull()
  })

  it('retains every correction action inside the overflow menu for linked series', async () => {
    servedIdentity = ({
      has_confirmed_identity: true,
      comicvine_issue_id: null,
      confirmed_mappings: [{ comicvine_id: 36956 }],
      candidate_mappings: [],
      has_unresolved: false,
    })

    renderPillar()

    const menu = await openCorrections()
    expect(within(menu).getByRole('menuitem', { name: 'Fix issue number' })).toBeInTheDocument()
    expect(within(menu).getByRole('menuitem', { name: 'Wrong series?' })).toBeInTheDocument()
    // A linked series still missing its story title keeps the direct Map series
    // repair path instead of forcing readers to Queue or Wrong series?.
    expect(within(menu).getByRole('menuitem', { name: 'Map series' })).toBeInTheDocument()
    // A confirmed mapping does not also offer the first-time match action.
    expect(within(menu).queryByRole('menuitem', { name: 'Find ComicVine match' })).toBeNull()
  })

  it('hides Map series for a linked series whose story title is already known', async () => {
    servedIdentity = ({
      has_confirmed_identity: true,
      comicvine_issue_id: null,
      confirmed_mappings: [{ comicvine_id: 36956 }],
      candidate_mappings: [],
      has_unresolved: false,
    })
    servedIntelligence = {
      comicvine_issue_id: '36956',
      comicvine_url: null,
      series_name: 'Stormwatch',
      series_id: 42,
      issue_number: '43',
      name: 'The Dark Side',
      description: null,
      image_url: null,
      cover_date: null,
      store_date: null,
      creators: [],
      story_arcs: [],
      metadata_status: 'complete',
      related_characters: [],
      related_teams: [],
      related_creators: [],
    }

    renderPillar()
    await waitFor(() =>
      expect(screen.getByTestId('comic-mapping-status')).toHaveAttribute('data-mapping-status', 'linked'),
    )

    const menu = await openCorrections()
    expect(within(menu).getByRole('menuitem', { name: 'Fix issue number' })).toBeInTheDocument()
    expect(within(menu).getByRole('menuitem', { name: 'Wrong series?' })).toBeInTheDocument()
    // A complete series offers no first-time mapping action.
    expect(within(menu).queryByRole('menuitem', { name: 'Map series' })).toBeNull()
    expect(within(menu).queryByRole('menuitem', { name: 'Find ComicVine match' })).toBeNull()
  })

  it('opens series mapping for an unlinked issue', async () => {
    servedIdentity = ({ has_confirmed_identity: false,
      comicvine_issue_id: null, confirmed_mappings: [],
      candidate_mappings: [], has_unresolved: false })
    renderPillar()
    await waitFor(() =>
      expect(screen.getByTestId('comic-mapping-status')).toHaveAttribute('data-mapping-status', 'unlinked'),
    )
    const menu = await openCorrections()
    fireEvent.click(within(menu).getByRole('menuitem', { name: 'Map series' }))
    const dialog = await screen.findByTestId('queue-map-series-dialog')
    expect(dialog).toHaveTextContent('Stormwatch Vol. 1')
    fireEvent.click(await within(dialog).findByRole('button', { name: /Stormwatch - WildStorm/ }))
    const previousCalls = transport.calls('GET /api/v2/comicvine/issues/77/identity').length
    fireEvent.click(await within(dialog).findByRole('button', { name: /^(Map|Update) 1 issue$/ }))
    await waitFor(() =>
      expect(transport.calls('GET /api/v2/comicvine/issues/77/identity').length).toBeGreaterThan(previousCalls),
    )
    fireEvent.click(within(dialog).getByRole('button', { name: 'Done' }))
    expect(screen.queryByTestId('queue-map-series-dialog')).not.toBeInTheDocument()
  })

  it('offers the first-time match action in the menu when no mapping is confirmed', async () => {
    servedIdentity = ({
      has_confirmed_identity: false,
      comicvine_issue_id: null,
      confirmed_mappings: [],
      candidate_mappings: [],
      has_unresolved: false,
    })

    renderPillar()

    const menu = await openCorrections()
    expect(within(menu).getByRole('menuitem', { name: 'Find ComicVine match' })).toBeInTheDocument()
    expect(within(menu).queryByRole('menuitem', { name: 'Wrong series?' })).toBeNull()
  })

  it('still opens the Fix Issue Number dialog from the overflow menu', async () => {
    servedIdentity = ({
      has_confirmed_identity: true,
      comicvine_issue_id: null,
      confirmed_mappings: [{ comicvine_id: 36956 }],
      candidate_mappings: [],
      has_unresolved: false,
    })

    renderPillar()

    const menu = await openCorrections()
    fireEvent.click(within(menu).getByRole('menuitem', { name: 'Fix issue number' }))

    expect(await screen.findByRole('dialog')).toHaveTextContent('Fix Issue Number')
    expect(screen.queryByRole('menu')).toBeNull()
  })

  it('marks Fix issue # unavailable instead of hiding it when there is no thread to correct', async () => {
    servedIdentity = ({
      has_confirmed_identity: true,
      comicvine_issue_id: null,
      confirmed_mappings: [{ comicvine_id: 36956 }],
      candidate_mappings: [],
      has_unresolved: false,
    })

    renderPillar(unlinkedThread)

    const menu = await openCorrections()
    const fixItem = within(menu).getByRole('menuitem', { name: 'Fix issue number' })
    expect(fixItem).toHaveAttribute('aria-disabled', 'true')

    fireEvent.click(fixItem)
    expect(screen.queryByRole('dialog')).toBeNull()
  })

  it('preserves keyboard and screen-reader access to the collapsed menu', async () => {
    const user = userEvent.setup()
    servedIdentity = ({
      has_confirmed_identity: true,
      comicvine_issue_id: null,
      confirmed_mappings: [{ comicvine_id: 36956 }],
      candidate_mappings: [],
      has_unresolved: false,
    })

    renderPillar()

    const trigger = await screen.findByRole('button', { name: 'Comic corrections' })
    expect(trigger).toHaveAttribute('aria-expanded', 'false')

    // ArrowDown opens and moves focus into the menu (menu-button pattern).
    trigger.focus()
    await user.keyboard('{ArrowDown}')
    const menu = await screen.findByRole('menu')
    expect(menu).toHaveAttribute('aria-label', 'Comic corrections')
    expect(trigger).toHaveAttribute('aria-expanded', 'true')

    const items = within(menu).getAllByRole('menuitem')
    expect(document.activeElement).toBe(items[0])

    await user.keyboard('{ArrowDown}')
    expect(document.activeElement).toBe(items[1])
    await user.keyboard('{ArrowUp}')
    expect(document.activeElement).toBe(items[0])

    // Escape closes and returns focus to the trigger.
    await user.keyboard('{Escape}')
    expect(screen.queryByRole('menu')).toBeNull()
    expect(document.activeElement).toBe(trigger)
    expect(trigger).toHaveAttribute('aria-expanded', 'false')

    // Enter re-opens from the keyboard and lands on the first item.
    await user.keyboard('{Enter}')
    await screen.findByRole('menu')
    expect(document.activeElement).toBe(screen.getByRole('menuitem', { name: 'Fix issue number' }))
  })

  it('returns focus to the trigger after a menu action opens a dialog', async () => {
    const user = userEvent.setup()
    servedIdentity = ({
      has_confirmed_identity: true,
      comicvine_issue_id: null,
      confirmed_mappings: [{ comicvine_id: 36956 }],
      candidate_mappings: [],
      has_unresolved: false,
    })

    renderPillar()

    const trigger = await screen.findByRole('button', { name: 'Comic corrections' })
    const menu = await openCorrections()
    fireEvent.click(within(menu).getByRole('menuitem', { name: 'Wrong series?' }))

    const dialog = await screen.findByRole('dialog')
    expect(dialog.contains(document.activeElement)).toBe(true)
    await user.keyboard('{Escape}')
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    expect(document.activeElement).toBe(trigger)
  })

  it('closes the overflow menu on an outside pointer press', async () => {
    servedIdentity = ({
      has_confirmed_identity: true,
      comicvine_issue_id: null,
      confirmed_mappings: [{ comicvine_id: 36956 }],
      candidate_mappings: [],
      has_unresolved: false,
    })

    renderPillar()

    await openCorrections()
    fireEvent.mouseDown(screen.getByTestId('comic-header-row'))
    expect(screen.queryByRole('menu')).toBeNull()
  })
})
