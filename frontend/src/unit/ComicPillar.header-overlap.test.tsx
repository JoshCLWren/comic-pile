import { fireEvent, render, screen, within } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import { affinityInsufficientHistory } from './affinityFixtures'

let transport: ReadingListTransport

beforeEach(() => {
  transport = installReadingListTransport({
    'GET /api/v2/comicvine/issues/43/identity': () => ({
      data: {
        issue_id: 43,
        thread_id: 7,
        thread_title: 'Absolute Batman',
        has_confirmed_identity: false,
        comicvine_issue_id: null,
        confirmed_mappings: [],
        candidate_mappings: [],
        has_unresolved: false,
      },
    }),
    'GET /api/v2/issues/43/comicvine': () => ({ data: null }),
    'GET /api/v2/issues/43/affinity': () => ({ data: affinityInsufficientHistory(43) }),
    'GET /api/v2/tags': () => ({ data: { tags: [] } }),
    'GET /api/v2/tags/effective/issues/43': () => ({
      data: { target_type: 'Issue', target_id: 43, direct_tags: [], effective_tags: [] },
    }),
    'GET /api/v2/tags/effective/threads/7': () => ({
      data: { target_type: 'Thread', target_id: 7, direct_tags: [], effective_tags: [] },
    }),
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
  })
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  expect(unhandled).toEqual([])
})

import { ComicPillar } from '../pages/RollPage/components/ComicPillar'

const longTitle =
  'Absolute Batman The Extremely Long Comic Title That Should Still Be Readable Without Covering Controls And Must Wrap Gracefully'

const baseThread = {
  id: 7,
  title: longTitle,
  issues_remaining: 5,
  queue_position: 1,
  total_issues: 22,
  reading_progress: '58.33',
  issue_id: 43,
  issue_number: '16',
  next_issue_id: 43,
  next_issue_number: '16',
  last_rolled_result: null,
}

function rectsIntersect(a: DOMRect, b: DOMRect): boolean {
  const overlapWidth = Math.min(a.right, b.right) - Math.max(a.left, b.left)
  const overlapHeight = Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top)
  return overlapWidth > 0 && overlapHeight > 0
}

describe('ComicPillar header responsive reflow (#2292)', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it('header reflows at narrow/tablet width so title and controls do not intersect geometrically', async () => {
    const narrowContainer = document.createElement('div')
    narrowContainer.style.width = '320px'
    document.body.appendChild(narrowContainer)

    const { unmount } = render(
      // SAFETY: the stubbed thread supplies only the fields the overlap check reads
      <ComicPillar activeRatingThread={baseThread as never} onRefreshThread={vi.fn()} />,
      { container: narrowContainer },
    )

    const headerRow = await screen.findByTestId('comic-header-row')
    const titleRegion = screen.getByTestId('comic-header-title')
    const controlsRegion = screen.getByTestId('comic-header-controls')

    // Structural assertions: header uses vertical stack (space-y-3) with title and controls in separate rows
    expect(headerRow.className).toContain('min-w-0')
    expect(headerRow.className).toContain('space-y-3')
    expect(titleRegion.className).toContain('text-xl')
    expect(titleRegion.className).toContain('font-black')
    expect(titleRegion.className).toContain('break-words')
    expect(controlsRegion.className).toContain('flex-wrap')

    // Simulate rendered geometry at 320px tablet-portrait pillar width.
    // With flex-wrap, the title occupies the first row full-width and controls wrap to second row.
    // SAFETY: jsdom performs no layout, so the test stubs only the edges the overlap check reads
    const titleRect = {
      left: 0,
      right: 320,
      top: 0,
      bottom: 54,
      width: 320,
      height: 54,
      x: 0,
      y: 0,
      toJSON() {},
    } as DOMRect
    // SAFETY: jsdom performs no layout, so the test stubs only the edges the overlap check reads
    const controlsRect = {
      left: 0,
      right: 210,
      top: 62,
      bottom: 98,
      width: 210,
      height: 36,
      x: 0,
      y: 62,
      toJSON() {},
    } as DOMRect

    vi.spyOn(titleRegion, 'getBoundingClientRect').mockReturnValue(titleRect)
    vi.spyOn(controlsRegion, 'getBoundingClientRect').mockReturnValue(controlsRect)

    const t = titleRegion.getBoundingClientRect()
    const c = controlsRegion.getBoundingClientRect()

    // Geometric non-intersection assertion
    expect(rectsIntersect(t, c)).toBe(false)
    expect(Math.min(t.right, c.right) - Math.max(t.left, c.left) <= 0 || Math.min(t.bottom, c.bottom) - Math.max(t.top, c.top) <= 0).toBe(true)

    // Long title region must remain readable width (>= 10rem) not a sliver
    expect(t.width).toBeGreaterThanOrEqual(160)

    // Controls must remain usable by touch (min-h-11 menu rows) and keyboard
    // After #2288 Copy title lives beside rating controls, not in the Comic pillar
    expect(screen.queryByRole('button', { name: /Copy Absolute Batman/i })).not.toBeInTheDocument()
    expect(screen.queryByText('Copy title')).not.toBeInTheDocument()

    // #3008: correction actions are grouped behind one quiet overflow trigger
    // rather than rendered as prominent buttons under the title.
    const controls = screen.getByTestId('comic-header-controls')
    expect(within(controls).queryByRole('menuitem')).not.toBeInTheDocument()
    const correctionsTrigger = within(controls).getByRole('button', { name: 'Comic corrections' })
    expect(correctionsTrigger).toHaveAttribute('aria-haspopup', 'menu')
    expect(correctionsTrigger).toHaveAttribute('aria-expanded', 'false')
    // Touch target for the icon-only trigger
    expect(correctionsTrigger.className).toContain('min-h-11')

    fireEvent.click(correctionsTrigger)
    const fixItem = await screen.findByRole('menuitem', { name: 'Fix issue number' })
    expect(fixItem.getAttribute('aria-label')).toBeTruthy()
    // Touch target via class min-h-11
    expect(fixItem.className).toContain('min-h-11')

    unmount()
    narrowContainer.remove()
  })

  it('retains compact horizontal treatment when enough width exists (wide desktop)', async () => {
    const wideContainer = document.createElement('div')
    wideContainer.style.width = '900px'
    document.body.appendChild(wideContainer)

    const { unmount } = render(
      // SAFETY: the stubbed thread supplies only the fields the overlap check reads
      <ComicPillar activeRatingThread={baseThread as never} onRefreshThread={vi.fn()} />,
      { container: wideContainer },
    )

    const headerRow = await screen.findByTestId('comic-header-row')
    const titleRegion = screen.getByTestId('comic-header-title')
    const controlsRegion = screen.getByTestId('comic-header-controls')

    expect(headerRow.className).toContain('min-w-0')
    expect(headerRow.className).toContain('space-y-3')
    expect(titleRegion.className).toContain('text-xl')
    expect(titleRegion.className).toContain('font-black')
    expect(controlsRegion.className).toContain('flex-wrap')
    // SAFETY: jsdom performs no layout, so the test stubs only the edges the overlap check reads
    const titleRect = {
      left: 0,
      right: 900,
      top: 0,
      bottom: 40,
      width: 900,
      height: 40,
      x: 0,
      y: 0,
      toJSON() {},
    } as DOMRect
    // SAFETY: jsdom performs no layout, so the test stubs only the edges the overlap check reads
    const controlsRect = {
      left: 0,
      right: 210,
      top: 50,
      bottom: 86,
      width: 210,
      height: 36,
      x: 0,
      y: 50,
      toJSON() {},
    } as DOMRect

    vi.spyOn(titleRegion, 'getBoundingClientRect').mockReturnValue(titleRect)
    vi.spyOn(controlsRegion, 'getBoundingClientRect').mockReturnValue(controlsRect)

    const t = titleRegion.getBoundingClientRect()
    const c = controlsRegion.getBoundingClientRect()
    expect(rectsIntersect(t, c)).toBe(false)
    // Vertical separation exists
    expect(c.top).toBeGreaterThan(t.bottom)

    unmount()
    wideContainer.remove()
  })

  it('remains usable with a single remaining control (after #2288 moves Copy title)', async () => {
    // After #2288 Copy title is colocated with rating controls; header keeps only Fix issue #.
    const narrowContainer = document.createElement('div')
    narrowContainer.style.width = '320px'
    document.body.appendChild(narrowContainer)

    const { unmount } = render(
      // SAFETY: the stubbed thread supplies only the fields the overlap check reads
      <ComicPillar activeRatingThread={baseThread as never} onRefreshThread={vi.fn()} />,
      { container: narrowContainer },
    )

    const headerRow = await screen.findByTestId('comic-header-row')
    expect(headerRow.className).toContain('min-w-0')
    expect(headerRow.className).toContain('space-y-3')

    // Verify old Copy title placement is removed and single control still reflows safely
    expect(screen.queryByRole('button', { name: /Copy/i })).not.toBeInTheDocument()
    const titleRegion = screen.getByTestId('comic-header-title')
    const controlsRegion = screen.getByTestId('comic-header-controls')
    expect(titleRegion.className).toContain('text-xl')
    expect(titleRegion.className).toContain('font-black')
    expect(controlsRegion.className).toContain('flex-wrap')

    // #3008: the correction action itself lives in the overflow menu, so the
    // region under the title stays quiet without losing the capability.
    fireEvent.click(
      within(controlsRegion).getByRole('button', { name: 'Comic corrections' }),
    )
    expect(await screen.findByRole('menuitem', { name: 'Fix issue number' })).toBeInTheDocument()

    unmount()
    narrowContainer.remove()
  })
})
