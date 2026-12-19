import { render, screen, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { ReadingListTransitMap } from '../components/readingLists/ReadingListTransitMap'
import type { ReadingListReader as ReaderView } from '../services/api-custom-cbl'
import type { IssueCard } from '../services/issueCardsApi'
import {
  TRANSIT_STOP_WINDOW,
  boundedTransitStart,
  buildTransitNeighborhood,
} from '../utils/readingListTransit'

function entry(
  issueId: number,
  position: number,
  threadId: number,
  overrides: Partial<ReaderView['entries'][number]> = {},
): ReaderView['entries'][number] {
  return {
    id: issueId,
    position,
    issue_id: issueId,
    thread_id: threadId,
    series_name: `Series ${threadId}`,
    issue_number: String(position),
    status: 'unread',
    gate: 'none',
    skipped: false,
    is_checkpoint: false,
    availability: 'available',
    checkpoint_target_issue_ids: [],
    ...overrides,
  }
}

function card(issueId: number, threadId: number, cover?: string): IssueCard {
  const card: IssueCard = {
    issue_id: issueId,
    thread_id: threadId,
    thread_title: `Series ${threadId}`,
    issue_number: String(issueId),
    status: 'unread',
    rating: null,
    mapping_state: 'confirmed',
    has_confirmed_identity: true,
  }
  if (cover) card.cover_image_url = cover
  return card
}

const alternating = (total: number) =>
  Array.from({ length: total }, (_, index) =>
    entry(index + 1, index + 1, index % 2 === 0 ? 101 : 102),
  )

describe('boundedTransitStart', () => {
  it('keeps first, middle and last selections inside one safe window', () => {
    expect(boundedTransitStart(91, 0)).toBe(0)
    expect(boundedTransitStart(91, 45)).toBe(43)
    expect(boundedTransitStart(91, 90)).toBe(85)
    expect(boundedTransitStart(3, 2)).toBe(0)
    expect(boundedTransitStart(0, 4)).toBe(0)
  })

  it('leads with two stops so an even window contains the selected issue and its next blocker', () => {
    const neighborhood = buildTransitNeighborhood(
      Array.from({ length: 12 }, (_, index) => entry(index + 1, index + 1, 101)),
      9,
    )
    expect(neighborhood.startIndex).toBe(6)
    expect(neighborhood.stops.map((stop) => stop.entry.position)).toEqual([7, 8, 9, 10, 11, 12])
    expect(neighborhood.bounded).toBe(true)
    expect(neighborhood.total).toBe(12)
  })
})

describe('buildTransitNeighborhood', () => {
  it('never renders more than the bounded window for a long saved list', () => {
    const neighborhood = buildTransitNeighborhood(alternating(91), 46)
    expect(neighborhood.stops).toHaveLength(TRANSIT_STOP_WINDOW)
    expect(neighborhood.startPosition).toBe(44)
    expect(neighborhood.endPosition).toBe(49)
    expect(neighborhood.total).toBe(91)
  })

  it('keeps the saved total as the position denominator when skipped entries are omitted upstream', () => {
    // 130 saved positions with 23 skipped spread through the list, so the
    // caller passes only the 107 visible entries. Saved positions index the
    // saved list, so the last window must read 125–130 of 130, never of 107.
    const skippedPositions = new Set(Array.from({ length: 23 }, (_, k) => 4 + k * 5))
    const visible = Array.from({ length: 130 }, (_, index) => index + 1)
      .filter((position) => !skippedPositions.has(position))
      .map((position) => entry(1000 + position, position, position % 2 === 0 ? 101 : 102))
    expect(visible).toHaveLength(107)

    const neighborhood = buildTransitNeighborhood(visible, 1130, undefined, null, 130)
    expect(neighborhood.total).toBe(107)
    expect(neighborhood.savedTotal).toBe(130)
    expect(neighborhood.startPosition).toBe(125)
    expect(neighborhood.endPosition).toBe(130)
    expect(neighborhood.bounded).toBe(true)
  })

  it('groups stops by stable thread id and preserves the saved sequence inside each track', () => {
    const entries = [
      entry(10, 7, 501),
      entry(20, 8, 502),
      entry(30, 9, 501),
      entry(40, 10, 502),
    ]
    const neighborhood = buildTransitNeighborhood(entries, 30)
    expect(neighborhood.tracks.map((track) => track.threadId)).toEqual([501, 502])
    expect(neighborhood.tracks[0].stops.map((stop) => stop.entry.position)).toEqual([7, 9])
    expect(neighborhood.tracks[1].stops.map((stop) => stop.entry.position)).toEqual([8, 10])
  })
})

describe('ReadingListTransitMap', () => {
  it('labels every stop with title, issue and position even without resolved covers', async () => {
    const entries = [
      entry(10, 7, 501),
      entry(20, 8, 502),
      entry(30, 9, 501),
      entry(40, 10, 502),
      entry(50, 11, 501),
      entry(60, 12, 502),
    ]
    const view: ReaderView = { list_id: 7, name: 'Julix', mode: 'strict', entries }
    const onSelect = vi.fn()
    render(
      <ReadingListTransitMap
        view={view}
        cardsByIssue={new Map([[
          30,
          card(
            30,
            501,
            'https://comicvine.gamespot.com/a/uploads/original/1/1234/issue-30.jpg',
          ),
        ]])}
        selectedIssueId={30}
        onSelectIssue={onSelect}
      />,
    )

    expect(screen.getByTestId('reading-list-transit-range')).toHaveTextContent('All 6 positions shown')
    expect(screen.getByRole('heading', { name: 'Julix' })).toBeVisible()
    expect(screen.getByText(/Strict order · 6 included issues/)).toBeVisible()
    expect(screen.getAllByTestId('reading-list-transit-track')).toHaveLength(2)
    const stops = screen.getAllByTestId('reading-list-transit-stop')
    expect(stops).toHaveLength(6)
    expect(stops[0]).toHaveAccessibleName('Position 7: Series 501 #7')
    expect(screen.getByRole('button', { name: 'Position 9: Series 501 #9' })).toHaveAttribute('aria-pressed', 'true')
    expect(stops[0]).toHaveTextContent('Series 501 #7')
    expect(stops[0].querySelector('img')).toBeNull()
    // A small stop requests the provider's compact variant, never full art.
    expect(within(screen.getByRole('button', { name: 'Position 9: Series 501 #9' })).getByRole('img', { name: 'Transit stop cover for Series 501 #9' })).toHaveAttribute(
      'src',
      'https://comicvine.gamespot.com/a/uploads/scale_small/1/1234/issue-30.jpg',
    )

    await userEvent.click(screen.getByRole('button', { name: 'Position 10: Series 502 #10' }))
    expect(onSelect).toHaveBeenCalledExactlyOnceWith(40)
  })

  it('moves the bounded window for first and last selections without implying the whole route is visible', () => {
    const entries = alternating(91)
    const { rerender } = render(
      <ReadingListTransitMap
        view={{ list_id: 7, name: 'Long list', mode: 'loose', entries }}
        cardsByIssue={new Map()}
        selectedIssueId={1}
        onSelectIssue={() => undefined}
      />,
    )
    expect(screen.getByTestId('reading-list-transit-range')).toHaveTextContent('Positions 1–6 of 91')
    expect(screen.getByText(/Nearby saved stops only/)).toBeVisible()
    expect(screen.getAllByTestId('reading-list-transit-stop')).toHaveLength(6)

    rerender(
      <ReadingListTransitMap
        view={{ list_id: 7, name: 'Long list', mode: 'loose', entries }}
        cardsByIssue={new Map()}
        selectedIssueId={91}
        onSelectIssue={() => undefined}
      />,
    )
    expect(screen.getByTestId('reading-list-transit-range')).toHaveTextContent('Positions 86–91 of 91')
    const stops = screen.getAllByTestId('reading-list-transit-stop')
    expect(stops).toHaveLength(6)
    expect(stops[5]).toHaveAccessibleName('Position 91: Series 101 #91')
  })

  it('renders saved-position ranges against the saved total when skipped entries are hidden', () => {
    // Regression for #6735: the reader omits skipped entries from the map
    // input, so the visible count (107) must never become the denominator
    // for saved positions that run to 130.
    const skippedPositions = new Set(Array.from({ length: 23 }, (_, k) => 4 + k * 5))
    const visible = Array.from({ length: 130 }, (_, index) => index + 1)
      .filter((position) => !skippedPositions.has(position))
      .map((position) => entry(1000 + position, position, position % 2 === 0 ? 101 : 102))
    render(
      <ReadingListTransitMap
        view={{ list_id: 7, name: 'Ultimate Universe', mode: 'loose', entries: visible }}
        cardsByIssue={new Map()}
        selectedIssueId={1130}
        onSelectIssue={() => undefined}
        totalEntryCount={130}
      />,
    )
    const range = screen.getByTestId('reading-list-transit-range')
    expect(range).toHaveTextContent('Positions 125–130 of 130')
    expect(range.textContent).not.toContain('of 107')
    expect(screen.getByText(/107 included issues/)).toBeVisible()
    expect(screen.getAllByTestId('reading-list-transit-stop')).toHaveLength(6)
  })

  it('does not claim every saved position is shown when the visible entries fit one window', () => {
    // 8 saved positions, 2 hidden skipped; all 6 visible stops fit the
    // window, but saved positions still run to 8.
    const entries = [1, 2, 4, 5, 7, 8].map((position) =>
      entry(position, position, position % 2 === 0 ? 101 : 102),
    )
    render(
      <ReadingListTransitMap
        view={{ list_id: 7, name: 'Short list', mode: 'loose', entries }}
        cardsByIssue={new Map()}
        selectedIssueId={1}
        onSelectIssue={() => undefined}
        totalEntryCount={8}
      />,
    )
    const range = screen.getByTestId('reading-list-transit-range')
    expect(range).toHaveTextContent('Positions 1–8 of 8')
    expect(range.textContent).not.toContain('All 6 positions shown')
  })
})
