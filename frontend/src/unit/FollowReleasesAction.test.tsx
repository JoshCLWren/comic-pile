import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { afterEach, describe, expect, it } from 'vitest'
import FollowReleasesAction from '../components/FollowReleasesAction'
import type { ThreadReleaseFollow } from '../services/api-release-subscriptions'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'

const FOLLOW_PATH = '/api/v2/threads/42/release-follow'

function followState(overrides: Partial<ThreadReleaseFollow>): ThreadReleaseFollow {
  return {
    thread_id: 42,
    eligible: true,
    following: false,
    follow_id: null,
    external_identity_id: 7,
    provider_volume_id: '4050-160294',
    provider_title: 'Absolute Batman',
    provider_issue_count: 25,
    enabled: false,
    append_list_id: null,
    last_synced_at: null,
    ...overrides,
  }
}

function renderAction() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(
    <QueryClientProvider client={client}>
      <FollowReleasesAction threadId={42} className="btn" />
    </QueryClientProvider>,
  )
}

describe('FollowReleasesAction', () => {
  let transport: ReadingListTransport

  afterEach(() => {
    const unhandled = transport.ledger.unhandled()
    transport.restore()
    expect(unhandled).toEqual([])
  })

  it('follows a mapped series from its thread without any Reading List', async () => {
    let state = followState({})
    transport = installReadingListTransport({
      [`GET ${FOLLOW_PATH}`]: () => ({ data: state }),
      [`PUT ${FOLLOW_PATH}`]: () => {
        state = followState({ following: true, enabled: true, follow_id: 9 })
        return { data: state }
      },
    })
    renderAction()

    const button = await screen.findByRole('button', { name: 'Follow releases' })
    expect(button).toHaveAttribute('aria-pressed', 'false')
    fireEvent.click(button)

    expect(await screen.findByRole('button', { name: 'Following releases' })).toHaveAttribute(
      'aria-pressed',
      'true',
    )
    expect(transport.calls(`PUT ${FOLLOW_PATH}`)).toHaveLength(1)
  })

  it('unfollows a followed series', async () => {
    let state = followState({ following: true, enabled: true, follow_id: 9 })
    transport = installReadingListTransport({
      [`GET ${FOLLOW_PATH}`]: () => ({ data: state }),
      [`DELETE ${FOLLOW_PATH}`]: () => {
        state = followState({})
        return { status: 204, data: null }
      },
    })
    renderAction()

    fireEvent.click(await screen.findByRole('button', { name: 'Following releases' }))
    expect(await screen.findByRole('button', { name: 'Follow releases' })).toBeVisible()
    expect(transport.calls(`DELETE ${FOLLOW_PATH}`)).toHaveLength(1)
  })

  it('renders nothing for a series without a single confirmed ComicVine mapping', async () => {
    transport = installReadingListTransport({
      [`GET ${FOLLOW_PATH}`]: () => ({ data: followState({ eligible: false, external_identity_id: null }) }),
    })
    const { container } = renderAction()

    await waitFor(() => expect(transport.calls(`GET ${FOLLOW_PATH}`)).toHaveLength(1))
    expect(container).toBeEmptyDOMElement()
  })
})
