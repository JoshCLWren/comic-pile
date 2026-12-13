/**
 * Roll header metadata hierarchy (#3011).
 *
 * Guards the polish defects reported on the Roll rating view:
 * - metadata separators render only between visible items and stay glued to
 *   the item they follow, so a wrap cannot strand a bare separator;
 * - the publication date is rendered once, not repeated per region;
 * - the story title reads as a subtitle of the main issue title instead of
 *   floating under the cover.
 */
import { render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { ComicVineIssueIntelligence } from '../services/api-comicvine'
import type { RatingThread } from '../pages/RollPage/types'

const { getIssueIntelligenceSpy, getIssueIdentitySpy } = vi.hoisted(() => ({
  getIssueIntelligenceSpy: vi.fn(),
  getIssueIdentitySpy: vi.fn().mockResolvedValue({
    has_confirmed_identity: true,
    comicvine_issue_id: '36956',
    confirmed_mappings: [],
    candidate_mappings: [],
    has_unresolved: false,
  }),
}))

vi.mock('../services/api-comicvine', () => ({
  comicVineApi: {
    searchSeries: vi.fn().mockResolvedValue({ query: '', results: [], total_available: 0 }),
    getSeriesIssues: vi.fn().mockResolvedValue({ comicvine_volume_id: 42, series_name: '', issues: [] }),
    getIssueIntelligence: getIssueIntelligenceSpy,
    getIssueIdentity: getIssueIdentitySpy,
    confirmIdentity: vi.fn().mockResolvedValue({}),
    replaceIdentity: vi.fn().mockResolvedValue({}),
    refreshMetadata: vi.fn(),
    applyCorrection: vi.fn(),
    listCorrections: vi.fn().mockResolvedValue([]),
    revertCorrection: vi.fn(),
  },
}))

vi.mock('../services/api-tags', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../services/api-tags')>()
  return {
    ...actual,
    tagsApi: {
      list: vi.fn().mockResolvedValue({ tags: [] }),
      effectiveForIssue: vi.fn().mockResolvedValue({
        target_type: 'Issue',
        target_id: 43,
        direct_tags: [],
        effective_tags: [],
      }),
      effectiveForThread: vi.fn().mockResolvedValue({
        target_type: 'Thread',
        target_id: 7,
        direct_tags: [],
        effective_tags: [],
      }),
      effectiveForPlan: vi.fn().mockResolvedValue({
        target_type: 'ContinuityPlan',
        target_id: 0,
        direct_tags: [],
        effective_tags: [],
      }),
    },
  }
})

vi.mock('../pages/RollPage/components/ComicIdentity', () => ({
  ComicIdentity: () => <div data-testid="comic-identity-stub" />,
}))

import { ComicPillar } from '../pages/RollPage/components/ComicPillar'

const STORE_DATE = '1993-06-15'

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

function intelligenceMetadata(
  overrides: Partial<ComicVineIssueIntelligence> = {},
): ComicVineIssueIntelligence {
  return {
    comicvine_issue_id: '36956',
    comicvine_url: null,
    series_name: 'Stormwatch',
    series_id: 42,
    issue_number: '43',
    name: 'The Dark Side',
    description: null,
    image_url: null,
    cover_date: null,
    store_date: STORE_DATE,
    creators: [],
    story_arcs: [],
    ...overrides,
  }
}

function renderPillar(thread: RatingThread = linkedThread, manual = false) {
  return render(<ComicPillar activeRatingThread={thread} manual={manual} onRefreshThread={vi.fn()} />)
}

function separatorTexts(progressLine: HTMLElement): string[] {
  return Array.from(progressLine.querySelectorAll('[aria-hidden="true"]')).map(
    (node) => node.textContent ?? '',
  )
}

describe('Roll header metadata hierarchy (#3011)', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it('separates only the visible metadata items and glues each separator to its item', async () => {
    getIssueIntelligenceSpy.mockResolvedValue(intelligenceMetadata())

    renderPillar()

    const progressLine = await screen.findByTestId('comic-progress-line')
    await waitFor(() => expect(progressLine.textContent).toContain('58% complete'))

    // Only the three progress facts are shown; separators sit strictly between
    // them, never before the first or after the last item.
    expect(progressLine.textContent).toBe('Issue #43\u00a0· 58% complete\u00a0· 5 left')
    expect(separatorTexts(progressLine)).toEqual(['\u00a0· ', '\u00a0· '])

    // A non-breaking space binds the separator to the item it follows, so a
    // wrapped line can never open with a dangling separator.
    for (const separator of Array.from(progressLine.querySelectorAll('[aria-hidden="true"]'))) {
      expect(separator.textContent?.startsWith('\u00a0')).toBe(true)
      expect(separator.parentElement?.firstChild).toBe(separator)
    }

    // Every item is atomic, so wrapping can only happen between items.
    for (const item of Array.from(progressLine.querySelectorAll('span'))) {
      if (!item.hasAttribute('aria-hidden')) {
        expect(item).toHaveClass('whitespace-nowrap')
      }
    }
  })

  it('does not infer position from read counts when later issues were read first', async () => {
    getIssueIntelligenceSpy.mockResolvedValue(intelligenceMetadata())
    renderPillar({ ...linkedThread, issue_number: '1', next_issue_number: '1',
      total_issues: 3, issues_remaining: 2 })
    await waitFor(() => expect(screen.getByTestId('comic-progress-line')).toBeInTheDocument())
    const line = screen.getByTestId('comic-progress-line')
    expect(line).toHaveTextContent('Issue #1')
    expect(line).not.toHaveTextContent('2 of 3')
  })

  it('drops the issue item and its separator when the running total is unknown', async () => {
    getIssueIntelligenceSpy.mockResolvedValue(intelligenceMetadata())

    renderPillar({ ...linkedThread, total_issues: null })

    const progressLine = await screen.findByTestId('comic-progress-line')
    await waitFor(() =>
      expect(getIssueIntelligenceSpy).toHaveBeenCalled(),
    )

    expect(progressLine.textContent).toBe('0% complete\u00a0· 5 left')
    expect(separatorTexts(progressLine)).toEqual(['\u00a0· '])
    expect(progressLine.textContent?.startsWith('\u00a0')).toBe(false)
  })

  it('renders the publication date once, never in the header metadata line', async () => {
    getIssueIntelligenceSpy.mockResolvedValue(intelligenceMetadata())

    renderPillar()

    const progressLine = await screen.findByTestId('comic-progress-line')
    await waitFor(() => expect(progressLine.textContent).toContain('58% complete'))

    const year = STORE_DATE.slice(0, 4)
    expect(progressLine.textContent).not.toContain(year)
    expect(document.body.textContent).not.toContain(year)
  })

  it('presents the story title as a subtitle of the main issue title', async () => {
    getIssueIntelligenceSpy.mockResolvedValue(intelligenceMetadata())

    renderPillar()

    const storyTitle = await screen.findByTestId('comic-story-title')
    expect(storyTitle.textContent).toBe('The Dark Side')

    const mainTitle = screen.getByTestId('comic-header-title')
    const progressLine = screen.getByTestId('comic-progress-line')

    // Subordinate to the main title, and inside the same title block.
    expect(storyTitle.className).toContain('text-sm')
    expect(mainTitle.className).toContain('text-xl')
    expect(
      mainTitle.compareDocumentPosition(storyTitle) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy()
    expect(
      storyTitle.compareDocumentPosition(progressLine) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy()
  })

  it('omits the story title when ComicVine has no issue name', async () => {
    getIssueIntelligenceSpy.mockResolvedValue(intelligenceMetadata({ name: null }))

    renderPillar()

    await screen.findByTestId('comic-header-title')
    await waitFor(() =>
      expect(getIssueIntelligenceSpy).toHaveBeenCalled(),
    )
    expect(screen.queryByTestId('comic-story-title')).toBeNull()
  })

  it.each([false, true])('preserves authored and alternate numbers but hides the provider number (manual=%s, #6193)', async (manual) => {
    getIssueIntelligenceSpy.mockResolvedValue(intelligenceMetadata({ issue_number: '101' }))

    renderPillar({
      ...linkedThread,
      issue_number: '3',
      next_issue_number: '3',
      issue_number_alias: '100',
      provider_issue_number: '101',
    }, manual)

    expect(await screen.findByTestId('comic-header-title')).toHaveTextContent('Stormwatch Vol. 1 #3 (100)')
    expect(screen.getByTestId('comic-issue-alias-number')).toHaveTextContent('(100)')
    expect(screen.queryByTestId('comic-issue-provider-number')).not.toBeInTheDocument()
  })

  it.each([false, true])('keeps the displayed issue and mapped ComicVine identity without Provider #18 (manual=%s, #6193)', async (manual) => {
    getIssueIdentitySpy.mockResolvedValue({
      has_confirmed_identity: true,
      comicvine_issue_id: '83111',
      confirmed_mappings: [],
      candidate_mappings: [],
      has_unresolved: false,
    })
    getIssueIntelligenceSpy.mockResolvedValue(intelligenceMetadata({
      comicvine_issue_id: '83111',
      series_name: 'Generation X',
      issue_number: '18',
      name: 'The Quality of Mercy',
    }))

    renderPillar({
      ...linkedThread,
      title: 'Generation X',
      issue_number: '46',
      next_issue_number: '46',
      provider_issue_number: '18',
    }, manual)

    expect(await screen.findByText('COMICVINE #83111')).toBeInTheDocument()
    expect(screen.getByTestId('comic-header-title')).toHaveTextContent('Generation X #46')
    expect(await screen.findByTestId('comic-story-title')).toHaveTextContent('The Quality of Mercy')
    expect(screen.queryByTestId('comic-issue-provider-number')).not.toBeInTheDocument()
    expect(screen.queryByText('Provider #18')).not.toBeInTheDocument()
  })
})
