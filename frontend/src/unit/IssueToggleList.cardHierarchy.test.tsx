import { fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { IssueToggleList } from '../pages/QueuePage/IssueToggleList'
import type {
  IssueToggleListApi,
  IssueToggleListDependenciesApi,
} from '../pages/QueuePage/IssueToggleList'
import type { Issue, IssueListResponse } from '../types'
import { issueCardsApi, type IssueCard } from '../services/issueCardsApi'

const issues: Issue[] = [
  {
    id: 101,
    thread_id: 99,
    issue_number: '1',
    status: 'unread',
    read_at: null,
    created_at: '2026-01-01T00:00:00Z',
  },
  {
    id: 102,
    thread_id: 99,
    issue_number: '2',
    status: 'read',
    read_at: '2026-01-01T00:00:00Z',
    created_at: '2026-01-01T00:00:00Z',
  },
]

const cards: IssueCard[] = [
  {
    issue_id: 101,
    thread_id: 99,
    thread_title: 'Daredevil',
    issue_number: '1',
    status: 'unread',
    rating: null,
    read_at: null,
    mapping_state: 'confirmed',
    has_confirmed_identity: false,
    comicvine_issue_id: null,
    cover_image_url: null,
  },
  {
    issue_id: 102,
    thread_id: 99,
    thread_title: 'Daredevil',
    issue_number: '2',
    status: 'read',
    rating: 4.5,
    read_at: '2026-01-01T00:00:00Z',
    mapping_state: 'confirmed',
    has_confirmed_identity: false,
    comicvine_issue_id: null,
    cover_image_url: null,
  },
]

const listed: IssueListResponse = {
  issues,
  total_count: issues.length,
  page_size: 100,
  next_page_token: null,
}

const issuesApi = {
  list: vi.fn<IssueToggleListApi['list']>(),
  create: vi.fn<IssueToggleListApi['create']>(),
  previewCreate: vi.fn<IssueToggleListApi['previewCreate']>(),
  markRead: vi.fn<IssueToggleListApi['markRead']>(),
  markUnread: vi.fn<IssueToggleListApi['markUnread']>(),
  reorder: vi.fn<IssueToggleListApi['reorder']>(),
}

const dependenciesApi = {
  listForThread: vi.fn<IssueToggleListDependenciesApi['listForThread']>(),
}

const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards')

async function renderList() {
  render(
    <IssueToggleList
      threadId={99}
      issuesApi={issuesApi}
      dependenciesApi={dependenciesApi}
    />,
  )
  await waitFor(() => expect(screen.getByTestId('issue-pill-101')).toBeInTheDocument())
  await waitFor(() => expect(screen.getByRole('button', {
    name: 'Reading and ComicVine match actions for Daredevil #1',
  })).toBeInTheDocument())
}

beforeEach(() => {
  vi.resetAllMocks()
  issuesApi.list.mockResolvedValue(listed)
  issuesApi.markRead.mockResolvedValue()
  issuesApi.markUnread.mockResolvedValue()
  dependenciesApi.listForThread.mockResolvedValue({ thread_id: 99, issues: [] })
  fetchCards.mockResolvedValue(cards)
})

describe('IssueToggleList shared card hierarchy (#8278)', () => {
  it('leads each issue pill with the compact trigger and no duplicate number or status', async () => {
    await renderList()
    const pill = screen.getByTestId('issue-pill-101')
    const trigger = within(pill).getByRole('button', {
      name: 'Reading and ComicVine match actions for Daredevil #1',
    })
    expect(trigger).toHaveClass('min-h-11', 'max-w-full')
    expect(trigger).toHaveTextContent('Daredevil #1')
    expect(trigger).toHaveTextContent('Unread · Read / Rate / Match')
    expect(within(pill).queryByText('#1')).not.toBeInTheDocument()
    expect(within(pill).queryByText('Unread', { exact: true })).not.toBeInTheDocument()

    const toggle = within(pill).getByRole('button', { name: 'Toggle issue #1' })
    expect(toggle).toHaveClass('min-h-11', 'min-w-11')
    expect(toggle).toHaveAttribute('aria-pressed', 'false')
    expect(toggle).not.toHaveTextContent('#1')
    expect(toggle).not.toHaveTextContent('Unread')
    expect(toggle.querySelector('svg')).toHaveAttribute('aria-hidden', 'true')

    const readPill = screen.getByTestId('issue-pill-102')
    const readTrigger = within(readPill).getByRole('button', {
      name: 'Reading and ComicVine match actions for Daredevil #2',
    })
    expect(readTrigger).toHaveTextContent('Read · Rated 4.5 · Read / Rate / Match')
    expect(within(readPill).getByRole('button', { name: 'Toggle issue #2' }))
      .toHaveAttribute('aria-pressed', 'true')
    expect(within(readPill).queryByText('Read', { exact: true })).not.toBeInTheDocument()
  })

  it('keeps the reorder row to one trigger identity with touch-sized move controls', async () => {
    await renderList()
    fireEvent.click(screen.getByTestId('issue-reorder-toggle'))
    const row = screen.getByTestId('issue-reorder-row-101')
    const trigger = within(row).getByRole('button', {
      name: 'Reading and ComicVine match actions for Daredevil #1',
    })
    expect(trigger).toHaveTextContent('Daredevil #1')
    expect(trigger).toHaveTextContent('Unread · Read / Rate / Match')
    expect(within(row).queryByText('#1')).not.toBeInTheDocument()
    expect(within(row).queryByText('Unread', { exact: true })).not.toBeInTheDocument()
    expect(within(row).queryByTestId('issue-toggle-101')).not.toBeInTheDocument()
    expect(within(row).getByTestId('issue-move-up-101')).toHaveClass('min-h-[44px]', 'min-w-[44px]')
    expect(within(row).getByTestId('issue-move-down-101')).toHaveClass('min-h-[44px]', 'min-w-[44px]')
  })

  it('keeps the read toggle keyboard-accessible after the visible label moves to the trigger', async () => {
    await renderList()
    const toggle = screen.getByTestId('issue-toggle-101')
    toggle.focus()
    expect(toggle).toHaveFocus()
    fireEvent.click(toggle)
    await waitFor(() => expect(issuesApi.markRead).toHaveBeenCalledWith(101))
  })
})
