import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { cleanup, fireEvent, render, screen } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { ComicIssueCard, ComicIssueCover } from '../components/ComicIssueCard'
import type { IssueCard } from '../services/issueCardsApi'
import { queryKeys } from '../query/queryKeys'
import { queryClient } from '../query/queryClient'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'

let transport: ReadingListTransport

beforeEach(() => {
  transport = installReadingListTransport({})
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  cleanup()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

it('records a loaded cover under its issue id for cache-only reuse (#6111)', () => {
  render(
    <ComicIssueCover
      issueId={75}
      coverImageUrl="https://comicvine.gamespot.com/a/uploads/scale_medium/cover.jpg"
      threadTitle="Cable"
      issueNumber="75"
    />,
  )
  fireEvent.load(screen.getByRole('img'))
  expect(queryClient.getQueryData(queryKeys.covers.issue(75))).toBe(
    'https://comicvine.gamespot.com/a/uploads/scale_medium/cover.jpg',
  )
})

it('does not announce missing art before a cold card projection or its image resolves', () => {
  const cover = 'https://example.com/batman-4.jpg'
  const projected: IssueCard = {
    issue_id: 804, thread_id: 80, thread_title: 'Batman', issue_number: '4',
    status: 'unread', rating: null, mapping_state: 'confirmed',
    has_confirmed_identity: true, cover_image_url: cover,
  }
  const client = new QueryClient()
  function view(issueId: number, card?: IssueCard) {
    return (
      <QueryClientProvider client={client}>
        <ComicIssueCard issueId={issueId} card={card} threadTitle="Batman" issueNumber="4" status="unread" showMapping={false} showStopReading={false} />
      </QueryClientProvider>
    )
  }
  const { rerender } = render(view(804))
  expect(screen.getByTestId('comic-issue-cover')).toBeVisible()
  expect(screen.queryByText('No cover')).not.toBeInTheDocument()
  expect(screen.queryByRole('img')).not.toBeInTheDocument()

  rerender(view(804, projected))
  const image = screen.getByRole('img', { name: 'Cover for Batman #4' })
  expect(image).toHaveAttribute('src', cover)
  expect(image).toHaveClass('opacity-0')
  expect(screen.queryByText('No cover')).not.toBeInTheDocument()

  fireEvent.load(image)
  expect(image).toHaveClass('opacity-100')

  // A refresh without a projection keeps the warmed exact issue on screen.
  rerender(view(804))
  expect(screen.getByRole('img')).toBe(image)
  expect(image).toHaveClass('opacity-100')

  // A reused card must not paint the last issue, even with identical labels.
  rerender(view(805, projected))
  expect(screen.queryByRole('img')).not.toBeInTheDocument()
  expect(screen.queryByText('No cover')).not.toBeInTheDocument()
  fireEvent.load(image)
  expect(client.getQueryData(queryKeys.covers.issue(805))).toBeUndefined()

  // A real empty projection remains a visible and accessible missing-cover state.
  rerender(view(805, { ...projected, issue_id: 805, cover_image_url: null }))
  expect(screen.getByLabelText('No cover for Batman #4')).toBeVisible()

  // Explicit absence also wins over cached art for the same issue.
  rerender(view(804, { ...projected, cover_image_url: null }))
  expect(screen.getByText('No cover')).toBeVisible()
  expect(screen.queryByRole('img')).not.toBeInTheDocument()
})
