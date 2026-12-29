import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { cleanup, fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ComicIssueAvailability, ComicIssueCard, ComicIssueCover, ComicIssueIdentity, ComicIssueRatingSlider } from '../components/ComicIssueCard'
import type { IssueCard, IssueReadRateResponse } from '../services/issueCardsApi'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'


type PatchResponder = (body: { status?: string; rating?: number }) => LedgerResponse | Promise<LedgerResponse>

let transport: ReadingListTransport
let patchResponder: PatchResponder

function patchCalls() { return transport.calls('PATCH /api/v2/issues/75') }
function identityCalls() { return transport.calls('GET /api/v2/comicvine/issues/75/identity') }
function patchBody(index: number) { return jsonBody<{ status?: string; rating?: number; idempotency_key?: string }>(patchCalls()[index]!) }

const card: IssueCard = {
  issue_id: 75, thread_id: 8, thread_title: 'Cable', issue_number: 'Annual 1', status: 'read',
  rating: 4, mapping_state: 'unmapped', has_confirmed_identity: false,
}
const receipt: IssueReadRateResponse = {
  issue: card, thread: { thread_id: 8, issues_remaining: 1, status: 'active' },
  read_event_created: false, rating_event_created: true, replayed: false,
}
function wrapper({ children }: { children: React.ReactNode }) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return <QueryClientProvider client={client}>{children}</QueryClientProvider>
}
function mount(status: 'read' | 'unread' = 'read') {
  const onMutated = vi.fn()
  render(<ComicIssueCard issueId={75} card={{ ...card, status }} threadTitle="Fallback" issueNumber="1" status={status} showMapping={false} onMutated={onMutated} />, { wrapper })
  return onMutated
}
beforeEach(() => {
  patchResponder = () => ({ data: receipt })
  const handlers: HandlerMap = {
    'PATCH /api/v2/issues/75': (request) => patchResponder(jsonBody(request)),
    'GET /api/v2/comicvine/issues/75/identity': () => ({
      data: {
        issue_id: 75, thread_id: 8, thread_title: 'Cable',
        has_confirmed_identity: false, comicvine_issue_id: null,
        confirmed_mappings: [], candidate_mappings: [], has_unresolved: false,
      },
    }),
    'GET /api/v2/comicvine/search/series': () => ({
      data: { query: '', results: [], total_available: 0, offset: 0, limit: 10, has_more: false, next_offset: null },
    }),
    'GET /api/v2/issues/75/comicvine': () => ({ data: null }),
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  cleanup()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

it('omits its own cover when the host already renders the provider art (#5751)', () => {
  render(
    <ComicIssueCard
      issueId={75}
      card={{ ...card, cover_image_url: 'https://comicvine.gamespot.com/cable-annual-1.jpg' }}
      threadTitle="Fallback"
      issueNumber="1"
      status="read"
      showMapping={false}
      showCover={false}
    />,
    { wrapper },
  )
  expect(screen.queryByTestId('comic-issue-cover')).not.toBeInTheDocument()
  expect(screen.getByRole('article', { name: 'Issue Cable #Annual 1' })).toBeVisible()
})
describe('shared direct issue card', () => {
  it('shows a pending save state until the write settles', async () => {
    let resolvePatch!: (response: LedgerResponse) => void
    let patchAttempts = 0
    patchResponder = () => {
      patchAttempts += 1
      if (patchAttempts === 1) {
        return new Promise<LedgerResponse>((resolve) => { resolvePatch = resolve })
      }
      return { data: receipt }
    }
    mount()
    await userEvent.click(screen.getByRole('button', { name: 'Edit rating' }))
    await userEvent.click(screen.getByRole('button', { name: 'Save rating' }))
    expect(await screen.findByRole('button', { name: 'Saving…' })).toBeDisabled()
    resolvePatch({ data: receipt })
    await waitFor(() =>
      expect(screen.queryByTestId('comic-issue-rating-editor')).not.toBeInTheDocument(),
    )
  })
  it('edits a persisted rating without sending a read status or another read', async () => {
    const onMutated = mount()
    expect(screen.getByText(/Rated 4/)).toBeVisible()
    await userEvent.click(screen.getByRole('button', { name: 'Edit rating' }))
    expect(screen.getByRole('slider')).toHaveValue('4')
    fireEvent.change(screen.getByRole('slider'), { target: { value: '4.5' } })
    await userEvent.click(screen.getByRole('button', { name: 'Save rating' }))
    await waitFor(() => expect(onMutated).toHaveBeenCalledWith(receipt))
    expect(patchCalls()).toHaveLength(1)
    expect(patchBody(0)).toMatchObject({ rating: 4.5 })
    expect(patchBody(0).status).toBeUndefined()
    expect(screen.queryByTestId('comic-issue-rating-editor')).not.toBeInTheDocument()
  })
  it('starts a fresh direct rating empty and never writes an unpicked default', async () => {
    render(<ComicIssueCard issueId={75} card={{ ...card, status: 'read', rating: null }} threadTitle="Cable" issueNumber="1" status="read" showMapping={false} />, { wrapper })
    await userEvent.click(screen.getByRole('button', { name: 'Edit rating' }))
    const slider = screen.getByRole('slider')
    const save = screen.getByRole('button', { name: 'Save rating' })
    expect(slider).toHaveAttribute('aria-valuetext', 'No rating yet')
    expect(save).toBeDisabled()
    expect(save).toHaveAccessibleDescription('Pick a rating first.')
    await userEvent.click(save)
    expect(patchCalls()).toEqual([])
    fireEvent.change(slider, { target: { value: '4' } })
    expect(save).toBeEnabled()
    await userEvent.click(save)
    await waitFor(() => expect(patchCalls()).toHaveLength(1))
    expect(patchBody(0)).toMatchObject({ rating: 4 })
  })
  it('retries an ambiguous rating failure with the same key and draft', async () => {
    let patchAttempts = 0
    patchResponder = () => {
      patchAttempts += 1
      if (patchAttempts === 1) throw new Error('save offline')
      return { data: receipt }
    }
    mount()
    await userEvent.click(screen.getByRole('button', { name: 'Edit rating' }))
    await userEvent.click(screen.getByRole('button', { name: 'Save rating' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('save offline')
    expect(screen.getByRole('slider')).toHaveValue('4')
    await userEvent.click(within(screen.getByRole('alert')).getByRole('button', { name: 'Retry' }))
    await waitFor(() => expect(screen.queryByRole('alert')).not.toBeInTheDocument())
    expect(patchCalls()).toHaveLength(2)
    expect(patchBody(1)).toEqual(patchBody(0))
  })
  it('retries an explicit unread correction without sending a rating', async () => {
    let patchAttempts = 0
    patchResponder = () => {
      patchAttempts += 1
      if (patchAttempts === 1) throw new Error('unread offline')
      return { data: receipt }
    }
    mount()
    await userEvent.click(screen.getByRole('button', { name: 'Mark unread' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('unread offline')
    await userEvent.click(screen.getByRole('button', { name: 'Retry' }))
    await waitFor(() => expect(screen.queryByRole('alert')).not.toBeInTheDocument())
    expect(patchBody(1)).toMatchObject({ status: 'unread' })
    expect(patchBody(1).rating).toBeUndefined()
    expect(patchBody(1)).toEqual(patchBody(0))
  })
  it('opens and cancels a manual read without writing and starts a changed intent with a fresh key', async () => {
    let patchAttempts = 0
    patchResponder = () => {
      patchAttempts += 1
      if (patchAttempts === 1) throw new Error('offline')
      return { data: receipt }
    }
    mount('unread')
    await userEvent.click(screen.getByRole('button', { name: 'Read now' }))
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }))
    expect(patchCalls()).toEqual([])
    await userEvent.click(screen.getByRole('button', { name: 'Rate / Mark read' }))
    await userEvent.click(screen.getByRole('button', { name: 'Mark read & save' }))
    await screen.findByRole('alert')
    fireEvent.change(screen.getByRole('slider'), { target: { value: '5' } })
    await userEvent.click(screen.getByRole('button', { name: 'Mark read & save' }))
    await waitFor(() => expect(patchCalls()).toHaveLength(2))
    expect(patchBody(1).idempotency_key).not.toBe(patchBody(0).idempotency_key)
    expect(patchBody(1).rating).toBe(5)
  })
  it('keeps unread correction locked while its direct write is pending', async () => {
    let finish: (response: LedgerResponse) => void = () => {}
    let patchAttempts = 0
    patchResponder = () => {
      patchAttempts += 1
      if (patchAttempts === 1) {
        return new Promise<LedgerResponse>((resolve) => { finish = resolve })
      }
      return { data: receipt }
    }
    mount()
    await userEvent.click(screen.getByRole('button', { name: 'Mark unread' }))
    expect(await screen.findByRole('button', { name: 'Saving…' })).toBeDisabled()
    expect(patchCalls()).toHaveLength(1)
    expect(patchBody(0)).toMatchObject({ status: 'unread' })
    finish({ data: receipt })
    await waitFor(() => expect(screen.getByRole('button', { name: 'Mark unread' })).toBeEnabled())
    expect(patchCalls()).toHaveLength(1)
  })
  it('shows explicit fallback recovery copy when a failed correction has no error detail', async () => {
    patchResponder = () => { throw new Error('') }
    mount()
    await userEvent.click(screen.getByRole('button', { name: 'Mark unread' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Could not save. Your rating was not recorded')
    expect(screen.getByRole('button', { name: 'Retry' })).toBeEnabled()
  })
  it('keeps external unowned entries free of personal read and correction controls', () => {
    render(<ComicIssueCard issueId={75} threadTitle="Cable" issueNumber="75" status="unread" isOwned={false} showMapping={false} variant="compact" advisory="Add this exact issue to your library." />, { wrapper })
    expect(screen.getByText('Add this exact issue to your library.')).toBeVisible()
    expect(screen.queryByRole('button')).not.toBeInTheDocument()
    expect(screen.getByTestId('comic-issue-card')).toHaveAttribute('data-variant', 'compact')
  })
})
describe('issue-specific cover and shared rating input', () => {
  it('uses the shared cover for Roll geometry at medium size without losing zoom access', () => {
    const image = 'https://comicvine.gamespot.com/a/uploads/scale_medium/cover.jpg'
    const onLoad = vi.fn()
    const { rerender } = render(
      <ComicIssueCover
        coverImageUrl={image}
        threadTitle="Hellboy"
        issueNumber="1"
        variant="featured"
        testId="roll-shared-cover"
        placeholderTestId="cover-placeholder"
        frameClassName="h-full w-full"
        frameStyle={{ aspectRatio: 'auto' }}
        imageClassName="h-full w-full object-contain"
        onImageLoad={onLoad}
      >
        <button type="button">View cover larger</button>
      </ComicIssueCover>,
    )
    expect(screen.getByTestId('roll-shared-cover')).toHaveStyle({ aspectRatio: 'auto' })
    expect(screen.getByRole('img', { name: 'Cover for Hellboy #1' })).toHaveAttribute('src', image)
    expect(screen.getByRole('button', { name: 'View cover larger' })).toBeVisible()
    fireEvent.load(screen.getByRole('img'))
    expect(onLoad).toHaveBeenCalledOnce()
    fireEvent.error(screen.getByRole('img'))
    expect(screen.getByTestId('cover-placeholder')).toBeVisible()
    expect(screen.queryByRole('button', { name: 'View cover larger' })).not.toBeInTheDocument()
    rerender(<ComicIssueCover coverImageUrl={null} threadTitle="Hellboy" issueNumber="2" />)
    expect(screen.getByTestId('comic-issue-cover-placeholder')).toHaveAttribute('aria-label', 'No cover for Hellboy #2')
  })
  it('treats the Roll featured cover as decorative while preserving accessible zoom controls', () => {
    const image = 'https://comicvine.gamespot.com/a/uploads/original/hellboy.jpg'
    const { container } = render(
      <ComicIssueCover
        coverImageUrl={image}
        threadTitle="Hellboy"
        issueNumber="3"
        variant="featured"
        altText=""
        testId="roll-decorative-cover"
      >
        <button type="button" aria-label="View cover larger">Zoom</button>
      </ComicIssueCover>,
    )
    expect(screen.getByTestId('roll-decorative-cover')).toBeVisible()
    expect(container.querySelector('img')).toHaveAttribute('alt', '')
    expect(screen.queryByRole('img')).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'View cover larger' })).toBeEnabled()
  })
  it('lets the shared featured identity be a Roll heading without inventing read status', () => {
    render(
      <ComicIssueIdentity
        threadTitle="Hellboy"
        issueNumber="12"
        status="unread"
        rating={null}
        variant="featured"
        heading
        headingTestId="comic-header-title"
        showStatus={false}
      />,
    )
    expect(screen.getByTestId('comic-header-title').tagName).toBe('H2')
    expect(screen.getByRole('heading', { name: 'Hellboy #12' })).toBeVisible()
    expect(screen.queryByText('Unread')).not.toBeInTheDocument()
  })
  it('keeps the provider URL unchanged, replaces broken art, and recovers on mapping change', () => {
    const first = 'https://comicvine.gamespot.com/a/cover.jpg?size=original'
    const second = 'https://comicvine.gamespot.com/b/annual.jpg'
    const onImageLoad = vi.fn<(img: HTMLImageElement) => void>()
    const { rerender } = render(<ComicIssueCover coverImageUrl={first} threadTitle="Cable" issueNumber="Annual 1" variant="featured" />)
    const firstImage = screen.getByRole('img')
    expect(firstImage).toHaveAttribute('src', first)
    expect(firstImage).toHaveAttribute('loading', 'eager')
    fireEvent.error(firstImage)
    expect(screen.getByTestId('comic-issue-cover-placeholder')).toHaveAttribute('aria-label', 'No cover for Cable #Annual 1')

    rerender(<ComicIssueCover coverImageUrl={second} threadTitle="Cable" issueNumber="Annual 1" variant="compact" onImageLoad={onImageLoad} />)
    const secondImage = screen.getByRole('img')
    expect(secondImage).not.toBe(firstImage)
    expect(secondImage).toHaveAttribute('src', second)
    expect(secondImage).toHaveAttribute('loading', 'lazy')
    expect(secondImage).toHaveClass('opacity-0')

    fireEvent.error(firstImage)
    expect(screen.queryByTestId('comic-issue-cover-placeholder')).not.toBeInTheDocument()
    expect(secondImage).toHaveClass('opacity-0')
    fireEvent.load(secondImage)
    expect(secondImage).toHaveClass('opacity-100')
    expect(onImageLoad).toHaveBeenCalledOnce()
    expect(onImageLoad).toHaveBeenCalledWith(secondImage)

    rerender(<ComicIssueCover coverImageUrl={first} threadTitle="Cable" issueNumber="Annual 1" variant="compact" onImageLoad={onImageLoad} />)
    const retriedFirst = screen.getByRole('img')
    expect(retriedFirst).not.toBe(secondImage)
    expect(retriedFirst).toHaveAttribute('src', first)
    expect(retriedFirst).toHaveClass('opacity-0')
    fireEvent.load(retriedFirst)
    expect(retriedFirst).toHaveClass('opacity-100')
    expect(onImageLoad).toHaveBeenCalledTimes(2)
    expect(onImageLoad).toHaveBeenLastCalledWith(retriedFirst)

    rerender(<ComicIssueCover coverImageUrl="" threadTitle="Cable" issueNumber="Annual 1" />)
    expect(screen.queryByRole('img')).not.toBeInTheDocument()
  })
  it('retries a failed cover after an intervening source change before loading', () => {
    const first = 'https://comicvine.gamespot.com/a/cover.jpg?size=original'
    const second = 'https://comicvine.gamespot.com/b/annual.jpg'
    const { rerender } = render(<ComicIssueCover coverImageUrl={first} threadTitle="Cable" issueNumber="Annual 1" />)
    const firstImage = screen.getByRole('img')
    fireEvent.error(firstImage)
    expect(screen.getByTestId('comic-issue-cover-placeholder')).toBeInTheDocument()

    rerender(<ComicIssueCover coverImageUrl={second} threadTitle="Cable" issueNumber="Annual 1" />)
    const pendingSecond = screen.getByRole('img')
    expect(pendingSecond).toHaveAttribute('src', second)
    expect(pendingSecond).toHaveClass('opacity-0')

    rerender(<ComicIssueCover coverImageUrl={first} threadTitle="Cable" issueNumber="Annual 1" />)
    const retriedFirst = screen.getByRole('img')
    expect(retriedFirst).not.toBe(firstImage)
    expect(retriedFirst).not.toBe(pendingSecond)
    expect(retriedFirst).toHaveAttribute('src', first)
    expect(retriedFirst).toHaveClass('opacity-0')
    expect(screen.queryByTestId('comic-issue-cover-placeholder')).not.toBeInTheDocument()

    fireEvent.load(retriedFirst)
    expect(retriedFirst).toHaveClass('opacity-100')
  })
  it('supports host-owned labels and value presentation without duplicate slider descriptions', () => {
    const change = vi.fn()
    const { rerender } = render(<ComicIssueRatingSlider value={3.5} onChange={change} showValue={false} showScaleNote={false} describedBy="host-description" inputId="host-input" />)
    expect(screen.getByRole('slider')).toHaveAttribute('aria-describedby', 'host-description')
    fireEvent.change(screen.getByRole('slider'), { target: { value: '4' } })
    expect(change).toHaveBeenCalledWith('4')
    expect(screen.queryByText('3.5')).not.toBeInTheDocument()
    rerender(<ComicIssueRatingSlider value={5} onChange={change} showValue={false} disabled />)
    expect(screen.getByRole('slider')).not.toHaveAttribute('aria-describedby')
    expect(screen.getByRole('slider')).toBeDisabled()
  })
})
describe('exact issue projection fallback and accessibility boundaries', () => {
  it('keeps an issue manually readable when a bounded card lookup omits its projection', async () => {
    const onMutated = vi.fn()
    render(
      <ComicIssueCard
        issueId={75}
        card={null}
        threadTitle="B.P.R.D."
        issueNumber="Winter Special"
        status="unread"
        showMapping={false}
        onMutated={onMutated}
      />,
      { wrapper },
    )
    expect(screen.getByTestId('comic-issue-card')).toHaveAttribute('aria-label', 'Issue B.P.R.D. #Winter Special')
    expect(screen.getByTestId('comic-issue-cover-placeholder')).toBeVisible()
    expect(screen.getByText('Unread')).toBeVisible()
    await userEvent.click(screen.getByRole('button', { name: 'Read now' }))
    expect(screen.getByRole('slider')).toHaveAttribute('aria-valuetext', 'No rating yet')
    expect(screen.getByText('Direct read only — does not change the die or My Comics.')).toBeVisible()
    const save = screen.getByRole('button', { name: 'Mark read & save' })
    expect(save).toBeDisabled()
    expect(save).toHaveAccessibleDescription('Pick a rating first.')
    await userEvent.click(save)
    expect(patchCalls()).toEqual([])
    fireEvent.change(screen.getByRole('slider'), { target: { value: '3.5' } })
    expect(save).toBeEnabled()
    await userEvent.click(save)
    await waitFor(() => expect(patchCalls()).toHaveLength(1))
    expect(patchBody(0)).toMatchObject({ status: 'read', rating: 3.5 })
    expect(patchBody(0).idempotency_key).toEqual(expect.any(String))
    await waitFor(() => expect(onMutated).toHaveBeenCalledWith(receipt))
  })
  it('prefers the canonical projection over a stale row without confusing the issue identity', () => {
    const url = 'https://comicvine.gamespot.com/a/annual-1.jpg?original=1'
    render(
      <ComicIssueCard
        issueId={75}
        card={{ ...card, rating: 4.5, cover_image_url: url }}
        threadTitle="Stale series"
        issueNumber="2"
        status="unread"
        rating={1}
        variant="featured"
        showMapping={false}
      />,
      { wrapper },
    )
    expect(screen.getByTestId('comic-issue-card')).toHaveAttribute('aria-label', 'Issue Cable #Annual 1')
    expect(screen.getByRole('img')).toHaveAttribute('src', url)
    expect(screen.getByRole('img')).toHaveAttribute('loading', 'eager')
    expect(screen.getByText(/Rated 4.5/)).toBeVisible()
    expect(screen.queryByRole('button', { name: 'Read now' })).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Edit rating' })).toBeEnabled()
  })
  it('preserves owning-row title, number and rating when optional projection fields are empty', async () => {
    render(
      <ComicIssueCard
        issueId={75}
        card={{ ...card, thread_title: '', issue_number: '', rating: null, cover_image_url: null }}
        threadTitle="The Dead Remembered"
        issueNumber="2"
        status="unread"
        rating={2.5}
        showMapping={false}
      />,
      { wrapper },
    )
    expect(screen.getByTestId('comic-issue-card')).toHaveAttribute('aria-label', 'Issue The Dead Remembered #2')
    expect(screen.getByText(/Rated 2.5/)).toBeVisible()
    await userEvent.click(screen.getByRole('button', { name: 'Edit rating' }))
    expect(screen.getByRole('slider')).toHaveValue('2.5')
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }))
    expect(patchCalls()).toEqual([])
  })
  it('only shows a rating for read issues with a stored value and hides empty advisories', () => {
    const { rerender } = render(
      <>
        <ComicIssueIdentity threadTitle="Cable" issueNumber="Annual 1" status="read" rating={null} variant="featured" />
        <ComicIssueAvailability advisory={null} />
      </>,
    )
    expect(screen.getByText('Read')).toBeVisible()
    expect(screen.queryByText(/Rated /)).not.toBeInTheDocument()
    expect(screen.queryByTestId('comic-issue-availability')).not.toBeInTheDocument()
    rerender(
      <>
        <ComicIssueIdentity threadTitle="Cable" issueNumber="Annual 1" status="unread" rating={4} />
        <ComicIssueAvailability advisory="Normally follows B.P.R.D." />
      </>,
    )
    expect(screen.getByText('Unread')).toBeVisible()
    expect(screen.queryByText(/Rated /)).not.toBeInTheDocument()
    expect(screen.getByTestId('comic-issue-availability')).toHaveTextContent('Normally follows B.P.R.D.')
  })
  it('keeps default slider value descriptions and clamps the painted track at its bounds', () => {
    const onChange = vi.fn()
    const { rerender } = render(<ComicIssueRatingSlider value={0} onChange={onChange} />)
    const slider = screen.getByRole('slider')
    expect(slider).toHaveAttribute('aria-describedby', 'comic-issue-rating-value')
    expect(screen.getByText('0.0')).toHaveAttribute('id', 'comic-issue-rating-value')
    expect(slider.style.getPropertyValue('--slider-fill')).toBe('0%')
    expect(screen.getByText('0.5 – 5.0 in half steps')).toBeVisible()
    rerender(<ComicIssueRatingSlider value={6} onChange={onChange} />)
    expect(slider.style.getPropertyValue('--slider-fill')).toBe('100%')
    expect(screen.getByText('6.0')).toBeVisible()
  })
})
describe('shared comic mapping integration', () => {
  it('maps the exact issue when batch metadata is present without gating direct corrections', async () => {
    const mapped = vi.fn()
    render(
      <ComicIssueCard
        issueId={75}
        card={{ ...card, mapping_state: 'confirmed', has_confirmed_identity: true, comicvine_issue_id: '987' }}
        threadTitle="Old title"
        issueNumber="1"
        status="read"
        variant="compact"
        onAddToLibrary={mapped}
      />,
      { wrapper },
    )
    expect(screen.getByTestId('comic-mapping-status')).toHaveTextContent('Matched')
    expect(screen.getByTestId('comic-mapping-change')).toHaveAttribute('aria-label', 'Change ComicVine match for issue #Annual 1')
    const providerIdentity = screen.getByTestId('comic-issue-provider-identity')
    expect(providerIdentity).toHaveTextContent('View on ComicVine')
    expect(providerIdentity).not.toHaveTextContent(/987/)
    expect(identityCalls()).toEqual([])
    expect(screen.getByTestId('comic-mapping-remove')).toBeVisible()
    expect(screen.getByTestId('comic-mapping-change')).toHaveTextContent('Change')
    expect(screen.getByRole('button', { name: 'Edit rating' })).toBeEnabled()
    await userEvent.click(screen.getByTestId('comic-mapping-change'))
    expect(await screen.findByRole('dialog')).toBeInTheDocument()
    expect(mapped).not.toHaveBeenCalled()
    expect(patchCalls()).toEqual([])
  })
  it('keeps mapping available while a saved rating draft survives a mapping refresh', async () => {
    const view = render(
      <ComicIssueCard
        issueId={75}
        card={{ ...card, mapping_state: 'confirmed', has_confirmed_identity: true, comicvine_issue_id: '987' }}
        threadTitle="Cable"
        issueNumber="Annual 1"
        status="read"
        variant="compact"
      />,
      { wrapper },
    )

    await userEvent.click(screen.getByRole('button', { name: 'Edit rating' }))
    fireEvent.change(screen.getByRole('slider'), { target: { value: '4.5' } })
    expect(screen.getByTestId('comic-mapping-action')).toBeVisible()
    await userEvent.click(screen.getByTestId('comic-mapping-change'))
    expect(patchCalls()).toEqual([])

    view.rerender(
      <ComicIssueCard
        issueId={75}
        card={{ ...card, rating: 2, mapping_state: 'confirmed', has_confirmed_identity: true, comicvine_issue_id: '654' }}
        threadTitle="Cable"
        issueNumber="Annual 1"
        status="read"
        variant="compact"
      />,
    )

    expect(screen.getByTestId('comic-issue-rating-editor')).toBeVisible()
    expect(screen.getByRole('slider')).toHaveValue('4.5')
    const providerIdentity = screen.getByTestId('comic-issue-provider-identity')
    expect(providerIdentity).toHaveTextContent('View on ComicVine')
    expect(providerIdentity).not.toHaveTextContent(/654/)
    await userEvent.click(screen.getByRole('button', { name: 'Save rating' }))
    await waitFor(() => expect(patchCalls()).toHaveLength(1))
    expect(patchBody(0)).toMatchObject({ rating: 4.5 })
    expect(patchBody(0).status).toBeUndefined()
  })
  it('keeps exact-issue mapping available while an unmapped comic is marked read', async () => {
    render(
      <ComicIssueCard
        issueId={75}
        card={{ ...card, status: 'unread', rating: null, mapping_state: 'unmapped', has_confirmed_identity: false }}
        threadTitle="Cable"
        issueNumber="Annual 1"
        status="unread"
      />,
      { wrapper },
    )

    await userEvent.click(screen.getByRole('button', { name: 'Read now' }))
    fireEvent.change(screen.getByRole('slider'), { target: { value: '5' } })
    expect(screen.getByTestId('comic-mapping-action')).toBeVisible()
    await userEvent.click(screen.getByTestId('comic-mapping-map'))
    expect(patchCalls()).toEqual([])
    expect(screen.getByRole('slider')).toHaveValue('5')

    await userEvent.click(screen.getByRole('button', { name: 'Mark read & save' }))
    await waitFor(() => expect(patchCalls()).toHaveLength(1))
    expect(patchBody(0)).toMatchObject({ status: 'read', rating: 5 })
  })
  it('marks ambiguous candidates for review while keeping direct read active', async () => {
    render(
      <ComicIssueCard
        issueId={75}
        card={{ ...card, status: 'unread', rating: null, thread_title: '', mapping_state: 'candidate', has_confirmed_identity: false }}
        threadTitle="Fallback series"
        issueNumber="2"
        status="unread"
      />,
      { wrapper },
    )
    expect(screen.getByTestId('comic-mapping-status')).toHaveTextContent('ComicVine match needs review')
    expect(screen.getByTestId('comic-mapping-map')).toHaveTextContent('Review ComicVine match')
    expect(identityCalls()).toEqual([])
    expect(screen.getByRole('button', { name: 'Read now' })).toBeEnabled()
    await userEvent.click(screen.getByRole('button', { name: 'Read now' }))
    expect(screen.getByRole('slider')).toHaveAttribute('aria-valuetext', 'No rating yet')
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }))
    expect(patchCalls()).toEqual([])
  })
  it('does not report unmapped or explicit none states as ambiguous provider mappings', () => {
    const { rerender } = render(
      <ComicIssueCard issueId={75} card={card} threadTitle="Cable" issueNumber="Annual 1" status="read" />,
      { wrapper },
    )
    expect(screen.getByTestId('comic-mapping-status')).toHaveTextContent('Not matched')
    rerender(
      <ComicIssueCard
        issueId={75}
        card={{ ...card, mapping_state: ' NONE ' }}
        threadTitle="Cable"
        issueNumber="Annual 1"
        status="read"
      />,
    )
    expect(screen.getByTestId('comic-mapping-status')).toHaveTextContent('Not matched')
  })
  it('keeps unowned provider cards actionable through Add to ComicPile with no personal writes', async () => {
    const add = vi.fn()
    render(
      <ComicIssueCard
        issueId={75}
        card={null}
        threadTitle="Provider comic"
        issueNumber="1"
        status="unread"
        isOwned={false}
        onAddToLibrary={add}
        variant="standard"
      />,
      { wrapper },
    )
    expect(screen.getByRole('button', { name: 'Add to ComicPile' })).toBeVisible()
    expect(screen.queryByTestId('comic-mapping-status')).not.toBeInTheDocument()
    expect(identityCalls()).toEqual([])
    expect(screen.queryByTestId('comic-mapping-map')).not.toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: 'Add to ComicPile' }))
    expect(add).toHaveBeenCalledOnce()
    expect(screen.queryByRole('button', { name: 'Read now' })).not.toBeInTheDocument()
    expect(patchCalls()).toEqual([])
  })
})
describe('dual issue numbering (#4652)', () => {
  it('renders authored and alternate numbers distinctly without provider-number display (#4652, #6193)', () => {
    render(
      <ComicIssueIdentity
        threadTitle="Saga"
        issueNumber="3"
        issueNumberAlias="100"
        status="unread"
        rating={null}
      />,
    )
    expect(screen.getByTestId('comic-issue-alias-number')).toHaveTextContent('(100)')
    expect(screen.queryByTestId('comic-issue-provider-number')).not.toBeInTheDocument()
    expect(screen.queryByText(/Provider #/)).not.toBeInTheDocument()
  })
  it('hides alias numbers that duplicate the authored number or are blank (#4652)', () => {
    const { rerender } = render(
      <ComicIssueIdentity
        threadTitle="Saga"
        issueNumber="3"
        issueNumberAlias=" 3 "
        status="unread"
        rating={null}
      />,
    )
    expect(screen.queryByTestId('comic-issue-alias-number')).not.toBeInTheDocument()
    rerender(
      <ComicIssueIdentity
        threadTitle="Saga"
        issueNumber="3"
        issueNumberAlias="   "
        status="unread"
        rating={null}
      />,
    )
    expect(screen.queryByTestId('comic-issue-alias-number')).not.toBeInTheDocument()
  })
  it('shows the exact ComicVine identity without a provider-issue label for a confirmed mapping (#6193)', () => {
    render(
      <ComicIssueCard
        issueId={75}
        card={{ ...card, issue_number: '3', issue_number_alias: '100', has_confirmed_identity: true, comicvine_issue_id: '4000-999', provider_issue_number: '100' }}
        threadTitle="Saga"
        issueNumber="3"
        status="read"
      />,
      { wrapper },
    )
    const providerIdentity = screen.getByTestId('comic-issue-provider-identity')
    expect(providerIdentity).toHaveTextContent('View on ComicVine')
    expect(providerIdentity).not.toHaveTextContent(/4000-999/)
    expect(screen.getByRole('link', { name: 'View on ComicVine' })).toHaveAttribute(
      'href',
      'https://comicvine.gamespot.com/issue/4000-999/',
    )
    expect(screen.getByRole('article', { name: 'Issue Cable #3 (100)' })).toBeVisible()
  })
  it.each([
    { status: 'unread' as const, alias: null, action: 'Rate / Mark read' },
    { status: 'read' as const, alias: '100', action: 'Edit rating' },
  ])('keeps alias read-only on a $status card and preserves exact-issue actions (#6738)', async ({ status, alias, action }) => {
    render(
      <ComicIssueCard issueId={75} card={{ ...card, status, issue_number: '3', issue_number_alias: alias }} threadTitle="Cable" issueNumber="3" status={status} />,
      { wrapper },
    )
    expect(screen.queryByRole('button', { name: /(?:add|edit|save) alias/i })).not.toBeInTheDocument()
    expect(screen.getByTestId('comic-mapping-map')).toBeVisible()
    expect(identityCalls()).toEqual([])
    if (alias) expect(screen.getByTestId('comic-issue-alias-number')).toHaveTextContent('(100)')
    await userEvent.click(screen.getByRole('button', { name: action }))
    expect(screen.getByTestId('comic-issue-rating-editor')).toBeVisible()
    expect(screen.queryByRole('textbox')).not.toBeInTheDocument()
    expect(patchCalls()).toEqual([])
  })
  it('exposes the one shared Stop reading action for the exact series (#6746)', async () => {
    render(
      <ComicIssueCard issueId={75} card={card} threadTitle="Cable" issueNumber="1" status="read" showMapping={false} />,
      { wrapper },
    )

    await userEvent.click(screen.getByRole('button', { name: 'Stop reading Cable' }))

    expect(screen.getByRole('dialog', { name: 'Stop reading this series' })).toBeInTheDocument()
  })
  it('does not repeat the series stop where the host already owns it (#6746)', () => {
    render(
      <ComicIssueCard issueId={75} card={card} threadTitle="Cable" issueNumber="1" status="read" showMapping={false} showStopReading={false} />,
      { wrapper },
    )

    expect(screen.queryByRole('button', { name: 'Stop reading Cable' })).not.toBeInTheDocument()
  })
})
