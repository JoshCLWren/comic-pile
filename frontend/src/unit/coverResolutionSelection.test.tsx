import { render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { ComicIssueCover } from '../components/ComicIssueCard'
import ComicVineSeriesResults from '../components/ComicVineSeriesResults'
import { ReadingListCoverStrip } from '../components/readingLists/ReadingListCoverStrip'
import { ReadingListTransitMap } from '../components/readingLists/ReadingListTransitMap'
import type { ReadingListReader as ReaderView } from '../services/api-custom-cbl'
import type { IssueCard } from '../services/issueCardsApi'

vi.mock('../components/ComicIssueMappingAction', () => ({ default: () => null }))

const ORIGINAL = 'https://comicvine.gamespot.com/a/uploads/original/11/117763/2403520-cover.jpg'
const SCALE_LARGE = 'https://comicvine.gamespot.com/a/uploads/scale_large/11/117763/2403520-cover.jpg'
const SCALE_SMALL = 'https://comicvine.gamespot.com/a/uploads/scale_small/11/117763/2403520-cover.jpg'
const SCALE_MEDIUM = 'https://comicvine.gamespot.com/a/uploads/scale_medium/11/117763/2403520-cover.jpg'
const NON_PROVIDER = 'https://images.example.test/covers/2403520-cover.jpg'

function card(issueId: number, cover: string | null): IssueCard {
  return {
    issue_id: issueId,
    thread_id: 501,
    thread_title: 'Series 501',
    issue_number: String(issueId),
    status: 'unread',
    rating: null,
    mapping_state: 'confirmed',
    has_confirmed_identity: true,
    cover_image_url: cover,
  }
}

function imgSrc(container: HTMLElement): string | null {
  return container.querySelector('img')?.getAttribute('src') ?? null
}

describe('cover resolution selection across surfaces (#6722)', () => {
  it('requests scale_small for the tiny Reading List cover strip, from original or scale_large', () => {
    const cardsByIssue = new Map<number, IssueCard>([
      [11, card(11, ORIGINAL)],
      [12, card(12, SCALE_LARGE)],
      [13, card(13, NON_PROVIDER)],
      [14, card(14, null)],
    ])
    const { container } = render(
      <ReadingListCoverStrip
        issueIds={[11, 12, 13, 14]}
        cardsByIssue={cardsByIssue}
        label="Reading list covers"
        max={4}
      />,
    )

    expect(screen.getByAltText('Cover for Series 501 #11')).toHaveAttribute('src', SCALE_SMALL)
    expect(screen.getByAltText('Cover for Series 501 #12')).toHaveAttribute(
      'src',
      'https://comicvine.gamespot.com/a/uploads/scale_small/11/117763/2403520-cover.jpg',
    )
    // Non-provider artwork keeps its exact wire URL; a missing cover is omitted.
    expect(screen.getByAltText('Cover for Series 501 #13')).toHaveAttribute('src', NON_PROVIDER)
    expect(screen.queryByAltText('Cover for Series 501 #14')).not.toBeInTheDocument()
    expect(container.querySelectorAll('img')).toHaveLength(3)
  })

  it('requests the identical scale_small URL for the same issue on the transit map', () => {
    const entry: ReaderView['entries'][number] = {
      id: 11,
      position: 1,
      issue_id: 11,
      thread_id: 501,
      series_name: 'Series 501',
      issue_number: '1',
      status: 'unread',
      gate: 'none',
      skipped: false,
      is_checkpoint: false,
      availability: 'available',
      checkpoint_target_issue_ids: [],
    }
    const view: ReaderView = { list_id: 7, name: 'Julix', mode: 'strict', entries: [entry] }
    render(
      <ReadingListTransitMap
        view={view}
        cardsByIssue={new Map([[11, card(11, SCALE_LARGE)]])}
        selectedIssueId={11}
        onSelectIssue={() => undefined}
      />,
    )

    expect(screen.getByRole('img', { name: 'Transit stop cover for Series 501 #1' })).toHaveAttribute(
      'src',
      SCALE_SMALL,
    )
  })

  it('requests scale_small for compact ComicVine series results and leaves unknown providers unchanged', () => {
    const { container, rerender } = render(
      <ComicVineSeriesResults
        seriesResults={[{
          comicvine_volume_id: 4050,
          name: 'Series 501',
          publisher: null,
          start_year: null,
          issue_count: null,
          site_detail_url: null,
          image_url: SCALE_LARGE,
        }]}
        pagination={{ offset: 0, limit: 10, hasMore: false, nextOffset: null }}
        searchLoading={false}
        onSelectSeries={() => undefined}
        onLoadMore={() => undefined}
      />,
    )
    expect(imgSrc(container)).toBe(SCALE_SMALL)

    rerender(
      <ComicVineSeriesResults
        seriesResults={[{
          comicvine_volume_id: 4050,
          name: 'Series 501',
          publisher: null,
          start_year: null,
          issue_count: null,
          site_detail_url: null,
          image_url: NON_PROVIDER,
        }]}
        pagination={{ offset: 0, limit: 10, hasMore: false, nextOffset: null }}
        searchLoading={false}
        onSelectSeries={() => undefined}
        onLoadMore={() => undefined}
      />,
    )
    expect(imgSrc(container)).toBe(NON_PROVIDER)
  })

  it('requests scale_medium for standard and featured ComicIssueCover from a scale_large source', () => {
    for (const variant of ['standard', 'featured'] as const) {
      const { container, unmount } = render(
        <ComicIssueCover
          coverImageUrl={SCALE_LARGE}
          threadTitle="Series 501"
          issueNumber="1"
          variant={variant}
        />,
      )
      expect(imgSrc(container), variant).toBe(SCALE_MEDIUM)
      unmount()
    }
  })

  it('yields the identical compact URL across the shared cover and the Reading List strip', () => {
    const shared = render(
      <ComicIssueCover coverImageUrl={ORIGINAL} threadTitle="Series 501" issueNumber="1" variant="compact" />,
    )
    const sharedSrc = imgSrc(shared.container)
    shared.unmount()

    render(
      <ReadingListCoverStrip
        issueIds={[11]}
        cardsByIssue={new Map([[11, card(11, ORIGINAL)]])}
        label="Reading list covers"
      />,
    )
    expect(sharedSrc).toBe(SCALE_SMALL)
    expect(screen.getByAltText('Cover for Series 501 #11')).toHaveAttribute('src', sharedSrc)
  })

  it('keeps a missing cover accessible with no image request', () => {
    const { container } = render(
      <ComicIssueCover coverImageUrl={null} threadTitle="Series 501" issueNumber="1" variant="compact" />,
    )
    expect(container.querySelector('img')).toBeNull()
    const placeholder = screen.getByTestId('comic-issue-cover-placeholder')
    expect(placeholder).toHaveAttribute('aria-label', 'No cover for Series 501 #1')
    expect(placeholder).toHaveTextContent('No cover')
  })
})

vi.mock('../components/ComicIssueMappingAction', () => ({ default: () => null }))
