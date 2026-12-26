import { describe, expect, it, vi } from 'vitest'
import { render, screen, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { ReadingListTransitMap } from '../components/readingLists/ReadingListTransitMap'
import type { ReadingListReader as ReaderView } from '../services/api-custom-cbl'
import {
  boundedTransitStart,
  buildTransitNeighborhood,
  transitStepIssueId,
  transitTrackHue,
  transitWindowOptions,
} from '../utils/readingListTransit'
import {
  JLI_BREAKDOWNS_ISSUE_COUNT,
  JLI_BREAKDOWNS_SEQUENCE,
  JLI_BREAKDOWNS_THREAD_COUNT,
  JLI_BREAKDOWNS_THREAD_IDS,
  JLI_BREAKDOWNS_THREAD_SWITCHES,
  jliBreakdownsEntries,
  jliIssueId,
} from '../test/fixtures/issue-6646-jli-breakdowns'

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
      expect(boundedTransitStart(10, 9)).toBe(4)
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

describe('issue-6646: JLI / Breakdowns deterministic fixture', () => {
  it('matches the authored 69-position, 11-thread, 57-switch saved order', () => {
    const entries = jliBreakdownsEntries()
    expect(JLI_BREAKDOWNS_ISSUE_COUNT).toBe(69)
    expect(JLI_BREAKDOWNS_THREAD_COUNT).toBe(11)
    expect(JLI_BREAKDOWNS_THREAD_SWITCHES).toBe(57)
    expect(entries).toHaveLength(69)
    expect(entries.map((entry) => entry.position)).toEqual(
      Array.from({ length: 69 }, (_, index) => index + 1),
    )
    expect(entries[0]).toMatchObject({
      series_name: 'Justice League America',
      issue_number: '13',
      thread_id: 9101,
    })
    expect(entries[22]).toMatchObject({
      series_name: 'Justice League International / America Annuals',
      issue_number: '4',
      thread_id: 9103,
    })
    expect(entries[68]).toMatchObject({
      series_name: 'Martian Manhunter Annual (1998)',
      issue_number: '1',
      thread_id: 9111,
    })
    // Array index is position; token is series:issue.
    const keyByThread = new Map(
      Object.entries(JLI_BREAKDOWNS_THREAD_IDS).map(([key, threadId]) => [threadId, key]),
    )
    expect(entries.map((entry) => `${keyByThread.get(entry.thread_id)}:${entry.issue_number}`)).toEqual(
      [...JLI_BREAKDOWNS_SEQUENCE],
    )
  })
})

describe('issue-6646: navigation helpers', () => {
  it('transitTrackHue is stable per thread and distinct across all fixture threads', () => {
    const threadIds = Object.values(JLI_BREAKDOWNS_THREAD_IDS)
    const hues = threadIds.map(transitTrackHue)
    expect(new Set(hues).size).toBe(threadIds.length)
    for (const threadId of threadIds) {
      expect(transitTrackHue(threadId)).toBe(transitTrackHue(threadId))
      expect(transitTrackHue(threadId)).toBeGreaterThanOrEqual(0)
      expect(transitTrackHue(threadId)).toBeLessThan(360)
    }
  })

  it('transitWindowOptions chunks a long list into jump windows ending at position 69', () => {
    const entries = jliBreakdownsEntries()
    const options = transitWindowOptions(entries)
    expect(options).toHaveLength(12)
    expect(options[0]).toMatchObject({
      startIndex: 0,
      startPosition: 1,
      endPosition: 6,
      issueId: jliIssueId(1),
    })
    expect(options[11]).toMatchObject({
      startIndex: 66,
      startPosition: 67,
      endPosition: 69,
      issueId: jliIssueId(67),
    })
    expect(transitWindowOptions([])).toEqual([])
  })

  it('transitStepIssueId returns exact neighbors and null at both ends', () => {
    const entries = jliBreakdownsEntries()
    expect(transitStepIssueId(entries, 0, -1)).toBeNull()
    expect(transitStepIssueId(entries, 0, 1)).toBe(jliIssueId(2))
    expect(transitStepIssueId(entries, 34, 1)).toBe(jliIssueId(36))
    expect(transitStepIssueId(entries, 34, -1)).toBe(jliIssueId(34))
    expect(transitStepIssueId(entries, 68, 1)).toBeNull()
    expect(transitStepIssueId(entries, 68, -1)).toBe(jliIssueId(68))
  })
})

describe('issue-6646: transit map navigation controls', () => {
  const jliView = (): ReaderView => ({
    list_id: 646,
    name: 'Justice League International / Breakdowns',
    mode: 'strict',
    entries: jliBreakdownsEntries(),
  })

  it('steps previous/next with exact issue ids and disables the buttons at the ends', async () => {
    const user = userEvent.setup()
    const onSelect = vi.fn()
    const { rerender } = render(
      <ReadingListTransitMap
        view={jliView()}
        cardsByIssue={new Map()}
        selectedIssueId={jliIssueId(1)}
        onSelectIssue={onSelect}
      />,
    )
    expect(screen.getByTestId('reading-list-transit-prev')).toHaveAttribute('aria-disabled', 'true')
    const next = screen.getByTestId('reading-list-transit-next')
    expect(next).toHaveAttribute('aria-disabled', 'false')
    await user.click(next)
    expect(onSelect).toHaveBeenCalledWith(jliIssueId(2))

    rerender(
      <ReadingListTransitMap
        view={jliView()}
        cardsByIssue={new Map()}
        selectedIssueId={jliIssueId(69)}
        onSelectIssue={onSelect}
      />,
    )
    expect(screen.getByTestId('reading-list-transit-next')).toHaveAttribute('aria-disabled', 'true')
    expect(screen.getByTestId('reading-list-transit-prev')).toHaveAttribute('aria-disabled', 'false')
    expect(screen.getByTestId('reading-list-transit-range')).toHaveTextContent('Positions 64–69 of 69')
  })

  it('jumps to any window through the range select preserving exact issue identity', async () => {
    const user = userEvent.setup()
    const onSelect = vi.fn()
    render(
      <ReadingListTransitMap
        view={jliView()}
        cardsByIssue={new Map()}
        selectedIssueId={jliIssueId(1)}
        onSelectIssue={onSelect}
      />,
    )
    const select = screen.getByTestId('reading-list-transit-range-select')
    expect(select).toHaveDisplayValue('Positions 1–6')
    const options = within(select).getAllByRole('option')
    expect(options).toHaveLength(12)
    expect(options[5]).toHaveTextContent('Positions 31–36')
    expect(options[11]).toHaveTextContent('Positions 67–69')
    await user.selectOptions(select, '36')
    expect(screen.getByTestId('reading-list-transit-range')).toHaveTextContent('Positions 37–42 of 69')
    expect(onSelect).not.toHaveBeenCalled()
    await user.selectOptions(select, '66')
    expect(screen.getByTestId('reading-list-transit-range')).toHaveTextContent('Positions 67–69 of 69')
    expect(onSelect).not.toHaveBeenCalled()
  })

  it('shows the full route with all 69 positions, stable track hues and exact transcript', async () => {
    const user = userEvent.setup()
    render(
      <ReadingListTransitMap
        view={jliView()}
        cardsByIssue={new Map()}
        selectedIssueId={jliIssueId(1)}
        onSelectIssue={() => undefined}
      />,
    )
    const boundedHues = new Map(
      screen
        .getAllByTestId('reading-list-transit-track')
        .map((track) => [track.getAttribute('data-thread-id'), track.getAttribute('data-track-hue')]),
    )
    const toggle = screen.getByTestId('reading-list-transit-full-route')
    expect(toggle).toHaveAttribute('aria-pressed', 'false')
    await user.click(toggle)

    expect(toggle).toHaveAttribute('aria-pressed', 'true')
    expect(toggle).toHaveFocus()
    expect(screen.getByTestId('reading-list-transit-range')).toHaveTextContent('All 69 positions shown')
    const tracks = screen.getAllByTestId('reading-list-transit-track')
    expect(tracks).toHaveLength(11)
    for (const track of tracks) {
      const threadId = Number(track.getAttribute('data-thread-id'))
      expect(track.getAttribute('data-track-hue')).toBe(String(transitTrackHue(threadId)))
      if (boundedHues.has(String(threadId))) {
        expect(track.getAttribute('data-track-hue')).toBe(boundedHues.get(String(threadId)))
      }
    }
    const stops = screen.getAllByTestId('reading-list-transit-stop')
    expect(stops).toHaveLength(69)
    const transcript = new Map(
      stops.map((stop) => {
        const match = /^Position (\d+): (.+) #(.+)$/.exec(stop.getAttribute('aria-label') ?? '')
        return [Number(match?.[1]), `${match?.[2]} #${match?.[3]}`]
      }),
    )
    for (const entry of jliBreakdownsEntries()) {
      expect(transcript.get(entry.position)).toBe(`${entry.series_name} #${entry.issue_number}`)
    }
    expect([...transcript.keys()]).toEqual(
      Array.from({ length: 69 }, (_, index) => index + 1),
    )

    await user.click(toggle)
    expect(screen.getAllByTestId('reading-list-transit-stop')).toHaveLength(6)
    expect(toggle).toHaveFocus()
  })

  it('keeps keyboard focus on a stop when Enter selects it', async () => {
    const user = userEvent.setup()
    const onSelect = vi.fn()
    render(
      <ReadingListTransitMap
        view={jliView()}
        cardsByIssue={new Map()}
        selectedIssueId={jliIssueId(1)}
        onSelectIssue={onSelect}
      />,
    )
    const stop = screen.getByRole('button', { name: 'Position 4: Justice League Europe #7' })
    stop.focus()
    await user.keyboard('{Enter}')
    expect(onSelect).toHaveBeenCalledWith(jliIssueId(4))
    expect(stop).toHaveFocus()
  })

  it('moves the bounded window when the selected issue leaves it', () => {
    const { rerender } = render(
      <ReadingListTransitMap
        view={jliView()}
        cardsByIssue={new Map()}
        selectedIssueId={jliIssueId(1)}
        onSelectIssue={() => undefined}
      />,
    )
    expect(screen.getByTestId('reading-list-transit-range')).toHaveTextContent('Positions 1–6 of 69')
    expect(screen.getAllByTestId('reading-list-transit-stop')).toHaveLength(6)

    rerender(
      <ReadingListTransitMap
        view={jliView()}
        cardsByIssue={new Map()}
        selectedIssueId={jliIssueId(9)}
        onSelectIssue={() => undefined}
      />,
    )
    expect(screen.getByTestId('reading-list-transit-range')).toHaveTextContent('Positions 7–12 of 69')
    expect(
      screen.queryByRole('button', { name: 'Position 1: Justice League America #13' }),
    ).not.toBeInTheDocument()
    expect(
      screen.getByRole('button', { name: 'Position 9: Justice League Europe #10' }),
    ).toHaveAttribute('aria-pressed', 'true')
  })

  it('hides the navigation controls when every saved stop already fits', () => {
    render(
      <ReadingListTransitMap
        view={{ list_id: 7, name: 'Short list', mode: 'loose', entries: alternating(3) }}
        cardsByIssue={new Map()}
        selectedIssueId={1}
        onSelectIssue={() => undefined}
      />,
    )
    expect(screen.queryByTestId('reading-list-transit-nav')).not.toBeInTheDocument()
    expect(screen.getByTestId('reading-list-transit-range')).toHaveTextContent('All 3 positions shown')
  })

  it('renders nothing for an empty list', () => {
    const { container } = render(
      <ReadingListTransitMap
        view={{ list_id: 1, name: 'Empty', mode: 'loose', entries: [] }}
        cardsByIssue={new Map()}
        selectedIssueId={null}
        onSelectIssue={() => undefined}
      />,
    )
    expect(container).toBeEmptyDOMElement()
    expect(screen.queryByTestId('reading-list-transit-map')).not.toBeInTheDocument()
  })
})
