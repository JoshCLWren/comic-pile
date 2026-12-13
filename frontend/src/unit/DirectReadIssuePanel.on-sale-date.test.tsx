import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import type { ReactNode } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { DirectReadIssuePanel } from '../components/DirectReadIssuePanel'
import { issuesApi } from '../services/api-issues'
import { issueCardsApi, type IssueCard } from '../services/issueCardsApi'
import { comicVineApi, type ComicVineIssueIntelligence } from '../services/api-comicvine'
import { tagsApi, type EffectiveTagsResponse } from '../services/api-tags'
import { queryKeys } from '../query/queryKeys'
import type { Issue } from '../types'

const getIssue = vi.spyOn(issuesApi, 'get')
const listIssues = vi.spyOn(issuesApi, 'list')
const setOnSaleDate = vi.spyOn(issuesApi, 'onSaleDate')
const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards')
const intelligence = vi.spyOn(comicVineApi, 'getIssueIntelligence')
const effectiveTags = vi.spyOn(tagsApi, 'effectiveForIssue')

const issue: Issue = {
  id: 91,
  thread_id: 7,
  issue_number: '1',
  status: 'unread',
  position: 1,
  created_at: '2026-12-11T00:00:00Z',
  read_at: null,
  on_sale_date: '2026-12-16',
}

// The owner's exact case is an unmapped issue: no provider identity exists,
// yet the on-sale date must still be editable.
const unmappedCard: IssueCard = {
  issue_id: 91,
  thread_id: 7,
  thread_title: 'Absolute Batman: Beyond Ark M',
  issue_number: '1',
  status: 'unread',
  rating: null,
  mapping_state: 'unmapped',
  has_confirmed_identity: false,
  cover_image_url: null,
}

const metadata: ComicVineIssueIntelligence = {
  comicvine_issue_id: null,
  comicvine_url: null,
  series_name: null,
  series_id: null,
  publisher: null,
  issue_number: null,
  name: null,
  description: null,
  image_url: null,
  cover_date: null,
  store_date: null,
  creators: [],
  story_arcs: [],
  metadata_status: 'not_mapped',
}

const tags: EffectiveTagsResponse = {
  target_type: 'Issue',
  target_id: 91,
  direct_tags: [],
  effective_tags: [],
}

function setup() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  )
  render(
    <DirectReadIssuePanel threadId={7} threadTitle="Saga" preferredIssueId={91} />,
    { wrapper },
  )
  return client
}

async function openDateEditor() {
  fireEvent.click(await screen.findByTestId('on-sale-date-open-91'))
  const editor = screen.getByTestId('on-sale-date-editor-91')
  return within(editor).getByLabelText(/On-sale date/)
}

beforeEach(() => {
  getIssue.mockReset()
  listIssues.mockReset()
  setOnSaleDate.mockReset()
  fetchCards.mockReset()
  intelligence.mockReset()
  effectiveTags.mockReset()
  getIssue.mockResolvedValue(issue)
  fetchCards.mockResolvedValue([unmappedCard])
  intelligence.mockResolvedValue(metadata)
  effectiveTags.mockResolvedValue(tags)
  setOnSaleDate.mockImplementation(async (_issueId, date) => ({
    issue_id: 91,
    on_sale_date: date,
  }))
})

describe('manual on-sale date editing', () => {
  it('sets, postpones and clears the date on the exact unmapped issue row', async () => {
    setup()
    const input = await openDateEditor()
    expect(input).toHaveValue('2026-12-16')

    fireEvent.change(input, { target: { value: '2026-12-23' } })
    fireEvent.click(screen.getByRole('button', { name: 'Save date' }))
    await waitFor(() => expect(setOnSaleDate).toHaveBeenLastCalledWith(91, '2026-12-23'))
    expect(await screen.findByTestId('on-sale-date-open-91')).toHaveTextContent(
      'On sale 2026-12-23',
    )

    fireEvent.click(screen.getByTestId('on-sale-date-open-91'))
    fireEvent.click(screen.getByRole('button', { name: 'Clear date' }))
    await waitFor(() => expect(setOnSaleDate).toHaveBeenLastCalledWith(91, null))
    expect(await screen.findByTestId('on-sale-date-open-91')).toHaveTextContent(
      'Set on-sale date',
    )

    // The same canonical issue id is corrected in place; no second issue row
    // is ever created by an availability edit.
    expect(setOnSaleDate.mock.calls.every(([issueId]) => issueId === 91)).toBe(true)
    expect(fetchCards).toHaveBeenCalled()
  })

  it('refreshes Queue, Roll and Reading List projections after a committed date', async () => {
    const client = setup()
    const queueKey = queryKeys.queue.pages()
    const rollKey = queryKeys.roll.eligibleIssueIdsAll()
    const listKey = queryKeys.readingPlans.all
    client.setQueryData(queueKey, { marker: 'queue' })
    client.setQueryData(rollKey, { marker: 'roll' })
    client.setQueryData(listKey, { marker: 'list' })

    const input = await openDateEditor()
    fireEvent.change(input, { target: { value: '2026-12-16' } })
    fireEvent.click(screen.getByRole('button', { name: 'Save date' }))

    await waitFor(() => expect(client.getQueryState(queueKey)?.isInvalidated).toBe(true))
    expect(client.getQueryState(rollKey)?.isInvalidated).toBe(true)
    expect(client.getQueryState(listKey)?.isInvalidated).toBe(true)
  })

  it('keeps the draft and reports the server detail when the write fails', async () => {
    setOnSaleDate.mockRejectedValueOnce(
      Object.assign(new Error('Request failed'), {
        response: { status: 422, data: { detail: 'on_sale_date must be an exact date' } },
      }),
    )
    setup()
    const input = await openDateEditor()
    fireEvent.change(input, { target: { value: '2026-12-23' } })
    fireEvent.click(screen.getByRole('button', { name: 'Save date' }))

    expect(await screen.findByRole('alert')).toHaveTextContent(
      'on_sale_date must be an exact date',
    )
    expect(
      within(screen.getByTestId('on-sale-date-editor-91')).getByLabelText(/On-sale date/),
    ).toHaveValue('2026-12-23')
    expect(screen.getByRole('button', { name: 'Save date' })).toBeEnabled()
  })
})
