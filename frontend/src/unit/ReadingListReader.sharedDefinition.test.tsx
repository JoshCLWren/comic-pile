import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor } from '@testing-library/react'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { ReadingListReader } from '../components/ReadingListReader'
import { customCBLApi, type ReadingListReader as ReaderView } from '../services/api-custom-cbl'
import { issuesApi } from '../services/api-issues'
import { tagsApi } from '../services/api-tags'
import { issueCardsApi } from '../services/issueCardsApi'

const mocks = vi.hoisted(() => ({
  globalCblApi: {
    list: vi.fn(),
    get: vi.fn(),
  },
}))

vi.mock('../services/api-custom-cbl', () => ({ customCBLApi: { getReader: vi.fn() } }))
vi.mock('../services/api-global-cbl', () => ({ globalCblApi: mocks.globalCblApi }))
vi.mock('../services/api-issues', () => ({ issuesApi: { markRead: vi.fn(), markUnread: vi.fn() } }))
vi.mock('../services/api-tags', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../services/api-tags')>()
  return { ...actual, tagsApi: { threadIssuesEffective: vi.fn().mockResolvedValue({ issues: [] }) } }
})
const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards')

const view: ReaderView = {
  list_id: 2, name: 'Julix', mode: 'strict', entries: [
    { id: 1, position: 1, issue_id: 10, thread_id: 1, series_name: 'The Dead Remembered', issue_number: '2', status: 'unread', gate: 'none', skipped: false, is_checkpoint: false, availability: 'available', checkpoint_target_issue_ids: [] },
  ],
}

const summary = {
  id: 77,
  definition_key: 'src:77',
  name: 'Shared Event Order',
  description: null,
  mode: 'strict' as const,
  authority_user_id: 999,
  is_authority: false,
  authority_custom_cbl_list_id: null,
  source_cbl_source_list_id: 10,
  source_revision_sha: null,
  source_content_hash: null,
  revision: 'rev-7',
  created_at: '2026-01-01T00:00:00Z',
  updated_at: '2026-01-01T00:00:00Z',
  entry_count: 2,
  adopter_count: 1,
  my_adoption_id: 42,
  my_custom_cbl_list_id: 2,
  my_resolved_entry_count: 1,
  my_unresolved_reference_count: 1,
}

const detail = {
  ...summary,
  entries: [
    { id: 1, position: 1, issue_id: 10, external_issue_identity_id: null, is_checkpoint: true, checkpoint_target_issue_ids: [], gate: 'none' as const },
    { id: 2, position: 2, issue_id: null, external_issue_identity_id: 9, is_checkpoint: false, checkpoint_target_issue_ids: [], gate: 'after_previous' as const },
  ],
  unresolved_references: [
    { id: 3, definition_id: 77, custom_cbl_list_id: 2, position: 2, external_issue_identity_id: 9, external_series_identity_id: null, series_name: 'Series B', issue_number: '4', volume_year: null, publication_year: null, evidence: null },
  ],
  my_unresolved_references: [
    { id: 3, definition_id: 77, custom_cbl_list_id: 2, position: 2, external_issue_identity_id: 9, external_series_identity_id: null, series_name: 'Series B', issue_number: '4', volume_year: null, publication_year: null, evidence: null },
  ],
  authored_fields: ['name', 'description', 'mode'],
  personal_fields: ['skips', 'overlap'],
}

function mount() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(<QueryClientProvider client={client}><MemoryRouter><ReadingListReader listId={2} /></MemoryRouter></QueryClientProvider>)
}

beforeEach(() => {
  vi.clearAllMocks()
  vi.mocked(customCBLApi.getReader).mockResolvedValue(structuredClone(view))
  fetchCards.mockImplementation(async (ids) =>
    ids.map((id) => ({ issue_id: id, thread_id: 1, thread_title: 'The Dead Remembered', issue_number: '2', status: 'unread', rating: null, mapping_state: 'unmapped', has_confirmed_identity: false })),
  )
  vi.mocked(issuesApi.markRead).mockResolvedValue()
  vi.mocked(issuesApi.markUnread).mockResolvedValue()
  vi.mocked(tagsApi.threadIssuesEffective).mockResolvedValue({ thread_id: 1, issues: [] })
  mocks.globalCblApi.list.mockResolvedValue({ definitions: [summary], next_page_token: null })
  mocks.globalCblApi.get.mockResolvedValue(detail)
})

describe('ReadingListReader shared definition', () => {
  it('shows the definition authored order, checkpoints, gates, and the caller mapping status together', async () => {
    mount()

    const section = await screen.findByTestId('reading-list-shared-definition')
    expect(section).toHaveTextContent('Mode:')
    expect(section).toHaveTextContent('strict')
    expect(section).toHaveTextContent('Authored entries: 2')

    const order = screen.getByTestId('shared-definition-authored-order')
    await waitFor(() => {
      expect(order).toHaveTextContent('#1')
      expect(order).toHaveTextContent('Mapped')
      expect(order).toHaveTextContent('checkpoint')
      expect(order).toHaveTextContent('#2')
      expect(order).toHaveTextContent('Unmapped for you')
      expect(order).toHaveTextContent('after_previous gate')
    })

    // The caller's unresolved entries are listed together with their position.
    expect(section).toHaveTextContent('Your unresolved entries')
    expect(section).toHaveTextContent('#2 Series B 4')
  })
})
