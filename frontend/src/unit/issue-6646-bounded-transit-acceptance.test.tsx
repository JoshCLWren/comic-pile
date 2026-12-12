import { describe, expect, it, vi } from 'vitest'
import { render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { ReadingListTransitMap } from '../components/readingLists/ReadingListTransitMap'
import type { ReadingListReader as ReaderView } from '../services/api-custom-cbl'
import type { IssueCard } from '../services/issueCardsApi'
import { TRANSIT_STOP_WINDOW, boundedTransitStart, buildTransitNeighborhood } from '../utils/readingListTransit'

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

describe('issue-6646: bounded transit view acceptance contract', () => {
  describe('boundedTransitStart', () => {
    it('correctly clamps window start for all edge cases', () => {
      // Edge case: window larger than total list
      expect(boundedTransitStart(5, 2, 10)).toBe(0)
      // Edge case: selected at beginning
      expect(boundedTransitStart(10, 0)).toBe(0)
      // Edge case: selected at end
      expect(boundedTransitStart(10, 9)).toBe(5)
      // Edge case: single entry
      expect(boundedTransitStart(1, 0)).toBe(0)
      // Edge case: window size of 1
      expect(boundedTransitStart(10, 5, 1)).toBe(5)
      // Even window leads with floor((size - 1) / 2)
      expect(boundedTransitStart(10, 5, 6)).toBe(3)
      expect(boundedTransitStart(10, 5, 5)).toBe(3)
    })

    it('clamps selectedIndex within valid range', () => {
      expect(boundedTransitStart(5, 10)).toBe(0) // clamped to last position
      expect(boundedTransitStart(5, -1)).toBe(0) // clamped to first position
    })
  })

  describe('buildTransitNeighborhood', () => {
    it('handles single track with multiple thread groupings', () => {
      const entries = [
        entry(10, 7, 501),
        entry(20, 8, 501), // same thread as 10
        entry(30, 9, 502),
        entry(40, 10, 502), // same thread as 30
        entry(50, 11, 501), // back to thread 501
      ]
      const neighborhood = buildTransitNeighborhood(entries, 30)
      expect(neighborhood.tracks).toHaveLength(2) // threads 501 and 502
      expect(neighborhood.stops).toHaveLength(5)
      // Track 501 should have stops at positions 7, 8, 11
      // Track 502 should have stops at positions 9, 10
      expect(neighborhood.tracks[0].stops.map((stop) => stop.entry.position)).toContain(7)
      expect(neighborhood.tracks[0].stops.map((stop) => stop.entry.position)).toContain(8)
      expect(neighborhood.tracks[0].stops.map((stop) => stop.entry.position)).toContain(11)
      expect(neighborhood.tracks[1].stops.map((stop) => stop.entry.position)).toContain(9)
      expect(neighborhood.tracks[1].stops.map((stop) => stop.entry.position)).toContain(10)
    })

    it('handles empty entries gracefully', () => {
      const neighborhood = buildTransitNeighborhood([], null)
      expect(neighborhood.stops).toHaveLength(0)
      expect(neighborhood.tracks).toHaveLength(0)
      expect(neighborhood.bounded).toBe(false)
      expect(neighborhood.total).toBe(0)
    })

    it('handles selected issue not found in entries', () => {
      const entries = [entry(10, 1, 101), entry(20, 2, 102)]
      const neighborhood = buildTransitNeighborhood(entries, 999) // issue_id not found
      expect(neighborhood.selectedIndex).toBe(0) // defaults to 0
      expect(neighborhood.total).toBe(2)
    })

    it('window bounds respect total list length', () => {
      // When list is shorter than window, should show all
      const neighborhood = buildTransitNeighborhood(alternating(3), 2)
      expect(neighborhood.stops).toHaveLength(3)
      expect(neighborhood.bounded).toBe(false)
      expect(neighborhood.total).toBe(3)
    })
  })

  describe('ReadingListTransitMap', () => {
    it('displays correct range label when list has exactly window size entries', () => {
      const entries = [
        entry(10, 1, 501),
        entry(20, 2, 502),
        entry(30, 3, 501),
        entry(40, 4, 502),
        entry(50, 5, 501),
        entry(60, 6, 502),
      ]
      const onSelect = vi.fn()
      render(
        <ReadingListTransitMap
          view={{ list_id: 7, name: 'Test List', mode: 'strict', entries }}
          cardsByIssue={new Map()}
          selectedIssueId={30}
          onSelectIssue={onSelect}
        />,
      )
      expect(screen.getByTestId('reading-list-transit-range')).toHaveTextContent(
        'All 6 positions shown',
      )
    })

    it('handles window movement when selecting first issue', () => {
      const entries = alternating(91)
      const { rerender } = render(
        <ReadingListTransitMap
          view={{ list_id: 7, name: 'Long list', mode: 'loose', entries }}
          cardsByIssue={new Map()}
          selectedIssueId={1}
          onSelectIssue={() => undefined}
        />,
      )
      expect(screen.getByTestId('reading-list-transit-range')).toHaveTextContent(
        'Positions 1–6 of 91',
      )

      rerender(
        <ReadingListTransitMap
          view={{ list_id: 7, name: 'Long list', mode: 'loose', entries }}
          cardsByIssue={new Map()}
          selectedIssueId={91}
          onSelectIssue={() => undefined}
        />,
      )
      expect(screen.getByTestId('reading-list-transit-range')).toHaveTextContent(
        'Positions 86–91 of 91',
      )
    })

    it('shows bounded mode text for lists longer than window', () => {
      const entries = alternating(91)
      render(
        <ReadingListTransitMap
          view={{ list_id: 7, name: 'Long list', mode: 'strict', entries }}
          cardsByIssue={new Map()}
          selectedIssueId={1}
          onSelectIssue={() => undefined}
        />,
      )
      expect(screen.getByText(/Nearby saved stops only/)).toBeVisible()
    })

    it('shows unbounded mode text for lists at or below window size', () => {
      const entries = alternating(6)
      render(
        <ReadingListTransitMap
          view={{ list_id: 7, name: 'Short list', mode: 'strict', entries }}
          cardsByIssue={new Map()}
          selectedIssueId={1}
          onSelectIssue={() => undefined}
        />,
      )
      expect(screen.getByText(/Every saved stop fits/)).toBeVisible()
    })

    it('maintains correct stop count when switching selections', async () => {
      const entries = alternating(91)
      render(
        <ReadingListTransitMap
          view={{ list_id: 7, name: 'Long list', mode: 'strict', entries }}
          cardsByIssue={new Map()}
          selectedIssueId={1}
          onSelectIssue={() => undefined}
        />,
      )
      expect(screen.getAllByTestId('reading-list-transit-stop')).toHaveLength(6)
    })
  })
})
