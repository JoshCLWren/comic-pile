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
import { render, screen, waitFor } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import api from '../services/api'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'
import type { ComicVineIssueIntelligence } from '../services/api-comicvine'
import type { RatingThread } from '../pages/RollPage/types'

import { ComicPillar } from '../pages/RollPage/components/ComicPillar'

const INTELLIGENCE = 'GET /api/v2/issues/77/comicvine'
const IDENTITY = 'GET /api/v2/comicvine/issues/77/identity'
const EFFECTIVE_TAGS = 'GET /api/v2/tags/effective/issues/77'
const AFFINITY = 'GET /api/v2/issues/77/affinity'
const originalAdapter = api.defaults.adapter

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

const CONFIRMED_IDENTITY = {
  has_confirmed_identity: true,
  comicvine_issue_id: '36956',
  confirmed_mappings: [],
  candidate_mappings: [],
  has_unresolved: false,
}

let ledger: NetworkLedger
let intelligence: ComicVineIssueIntelligence = intelligenceMetadata()
let identity = CONFIRMED_IDENTITY

/** Serve `metadata` as the issue's ComicVine intelligence. */
function serveIntelligence(metadata: ComicVineIssueIntelligence) {
  intelligence = metadata
}

function intelligenceReads(): number {
  return ledger.requests().filter((request) => `${request.method} ${request.path}` === INTELLIGENCE).length
}

describe('Roll header metadata hierarchy (#3011)', () => {
  beforeEach(() => {
    intelligence = intelligenceMetadata()
    identity = CONFIRMED_IDENTITY
    ledger = installNetworkLedger(api, {
      handlers: {
        [INTELLIGENCE]: () => ({ data: intelligence }),
        [IDENTITY]: () => ({ data: identity }),
        [EFFECTIVE_TAGS]: () => ({
          data: { target_type: 'Issue', target_id: 77, direct_tags: [], effective_tags: [] },
        }),
        // Affinity panel (#7023): no rated history in these fixtures.
        [AFFINITY]: () => ({
          data: {
            issue_id: 77,
            status: 'insufficient_history',
            estimate: 3.5,
            personal_mean: null,
            model: 'fallback_equal_namespaces',
            single_namespace: null,
            history_rows: 0,
            ignored_rows: 0,
            matching_evidence_issues: 0,
            known_feature_count: 0,
            target_feature_count: 0,
            coverage: 0,
            matched_display_labels: [],
            coefficients: [],
            contributions: [],
            backtest: {
              status: 'insufficient_history',
              model: 'fallback_equal_namespaces',
              single_namespace: null,
              validation_mae: null,
              validation_rmse: null,
              test_mae: null,
              test_rmse: null,
              train_rows: 0,
              validation_rows: 0,
              test_rows: 0,
              usable_rows: 0,
            },
          },
        }),
      },
    })
  })

  afterEach(() => {
    expect(ledger.unhandled().filter((request) => request !== 'GET /api/v2/auth/csrf')).toEqual([])
    api.defaults.adapter = originalAdapter
  })

  it('separates only the visible metadata items and glues each separator to its item', async () => {
    serveIntelligence(intelligenceMetadata())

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
    serveIntelligence(intelligenceMetadata())
    renderPillar({ ...linkedThread, issue_number: '1', next_issue_number: '1',
      total_issues: 3, issues_remaining: 2 })
    await waitFor(() => expect(screen.getByTestId('comic-progress-line')).toBeInTheDocument())
    const line = screen.getByTestId('comic-progress-line')
    expect(line).toHaveTextContent('Issue #1')
    expect(line).not.toHaveTextContent('2 of 3')
  })

  it('drops the issue item and its separator when the running total is unknown', async () => {
    serveIntelligence(intelligenceMetadata())

    renderPillar({ ...linkedThread, total_issues: null })

    const progressLine = await screen.findByTestId('comic-progress-line')
    await waitFor(() =>
      expect(intelligenceReads()).toBeGreaterThan(0),
    )

    expect(progressLine.textContent).toBe('0% complete\u00a0· 5 left')
    expect(separatorTexts(progressLine)).toEqual(['\u00a0· '])
    expect(progressLine.textContent?.startsWith('\u00a0')).toBe(false)
  })

  it('renders the publication date once, never in the header metadata line', async () => {
    serveIntelligence(intelligenceMetadata())

    renderPillar()

    const progressLine = await screen.findByTestId('comic-progress-line')
    await waitFor(() => expect(progressLine.textContent).toContain('58% complete'))

    const year = STORE_DATE.slice(0, 4)
    expect(progressLine.textContent).not.toContain(year)
    // The real ComicIdentity owns the one publication date on the page.
    expect(document.body.textContent?.split(year)).toHaveLength(2)
    expect(screen.getByText('Jun 15, 1993')).toBeInTheDocument()
  })

  it('presents the story title as a subtitle of the main issue title', async () => {
    serveIntelligence(intelligenceMetadata())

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
    serveIntelligence(intelligenceMetadata({ name: null }))

    renderPillar()

    await screen.findByTestId('comic-header-title')
    await waitFor(() =>
      expect(intelligenceReads()).toBeGreaterThan(0),
    )
    expect(screen.queryByTestId('comic-story-title')).toBeNull()
  })

  it.each([false, true])('preserves authored and alternate numbers but hides the provider number (manual=%s, #6193)', async (manual) => {
    serveIntelligence(intelligenceMetadata({ issue_number: '101' }))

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
    identity = { ...CONFIRMED_IDENTITY, comicvine_issue_id: '83111' }
    serveIntelligence(intelligenceMetadata({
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

    const comicvineLink = await screen.findByRole('link', { name: 'View on ComicVine' })
    expect(comicvineLink).toHaveAttribute('href', 'https://comicvine.gamespot.com/issue/4000-83111/')
    expect(screen.queryByText('COMICVINE #83111')).not.toBeInTheDocument()
    expect(screen.getByTestId('comic-header-title')).toHaveTextContent('Generation X #46')
    expect(await screen.findByTestId('comic-story-title')).toHaveTextContent('The Quality of Mercy')
    expect(screen.queryByTestId('comic-issue-provider-number')).not.toBeInTheDocument()
    expect(screen.queryByText('Provider #18')).not.toBeInTheDocument()
  })
})
