import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import type { CBLSourceListDiscoveryItem } from '../services/api-cbl-sources'
import { issueCardsApi } from '../services/issueCardsApi'
import { existingList } from './fixtures/customCblFixture'
import { previewResponse, serverReplacementPreview } from './fixtures/customCblReplacementSources'
import { installReadingListTransport, jsonBody, listSummary, type ReadingListTransport } from './testUtils/readingListTransport'

let transport: ReadingListTransport

const PREVIEW = 'POST /api/v2/reading-lists/9/replacements:preview'

function renderBuilder() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter><CustomCBLBuilder /></MemoryRouter>
    </QueryClientProvider>,
  )
}

async function openSourceCandidates(items: CBLSourceListDiscoveryItem[]) {
  transport.handlers['GET /api/v2/cblSources'] = () => ({ data: { items } })
  renderBuilder()
  fireEvent.click(screen.getByRole('button', { name: 'Create or edit custom list' }))
  fireEvent.change(await screen.findByLabelText('Custom list'), { target: { value: '9' } })
  await screen.findByText('Starman #55')
  fireEvent.click(screen.getByRole('button', { name: 'Replace using a shared reading list' }))
  fireEvent.change(screen.getByLabelText('Search shared reading lists'), { target: { value: 'Starman' } })
  fireEvent.click(screen.getByRole('button', { name: 'Find reading lists' }))
}

describe('CustomCBLBuilder source candidate titles', () => {
  beforeEach(() => {
    vi.resetAllMocks()
    vi.spyOn(issueCardsApi, 'fetchCards').mockResolvedValue([])
    transport = installReadingListTransport({
      'GET /api/v2/reading-lists': () => ({ data: [listSummary(existingList)] }),
      'GET /api/v2/reading-lists/9': () => ({ data: existingList }),
      'GET /api/v2/reading-lists/9/reader': () => ({ data: { entries: existingList.entries.map((entry) => ({ ...entry, availability: entry.status === 'read' ? 'read' : entry.skipped ? 'excluded' : 'available', explanation: null })) } }),
      'GET /api/v2/reading-lists/issue-candidates': () => ({ data: [] }),
      'GET /api/v2/reading-lists/9/replacement-snapshots/latest': () => ({ status: 404, data: { detail: 'No reversible replacement' } }),
      [PREVIEW]: () => ({ data: serverReplacementPreview }),
    })
  })

  afterEach(() => {
    const unhandled = transport.ledger.unhandled()
    transport.restore()
    expect(unhandled).toEqual([])
    vi.restoreAllMocks()
  })

  it('shows a reader-facing title instead of the raw source path and keeps the source target', async () => {
    const source = {
      id: 701,
      name: '',
      source_path: 'Marvel/Events/[Marvel] [2024] Omega run.cbl',
      source_repository: 'shared/cbls',
      declared_issue_count: 3,
      content_hash: 'hash-701',
      revision_sha: 'revision-701',
    }
    transport.handlers[`GET /api/v2/cblSources/${source.id}/adoptionPreview`] = () => ({ data: previewResponse([]) })
    await openSourceCandidates([source])

    const candidates = await screen.findByLabelText('Shared reading list results')
    const button = await within(candidates).findByRole('button', { name: /Omega run/ })
    expect(button).toHaveTextContent('Omega run')
    expect(candidates).not.toHaveTextContent('Marvel/Events')
    expect(candidates).not.toHaveTextContent('.cbl')
    expect(candidates).not.toHaveTextContent('[Marvel]')

    fireEvent.click(button)
    await waitFor(() => expect(transport.calls(`GET /api/v2/cblSources/${source.id}/adoptionPreview`)).toHaveLength(1))
    expect(transport.calls(PREVIEW).map((request) => jsonBody<{ source_list_id: number }>(request))).toContainEqual(
      expect.objectContaining({ source_list_id: source.id }),
    )
  })

  it('uses a plain fallback label when no readable source title exists', async () => {
    const source = {
      id: 702,
      name: '',
      source_path: '/mnt/bigdata/CBL-ReadingLists',
      source_repository: 'shared/cbls',
      declared_issue_count: 1,
      content_hash: 'hash-702',
      revision_sha: 'revision-702',
    }
    transport.handlers[`GET /api/v2/cblSources/${source.id}/adoptionPreview`] = () => ({ data: previewResponse([]) })
    await openSourceCandidates([source])

    const candidates = await screen.findByLabelText('Shared reading list results')
    const button = await within(candidates).findByRole('button', { name: /Reading list source/ })
    expect(candidates).not.toHaveTextContent('/mnt/bigdata')
    expect(candidates).not.toHaveTextContent('CBL-ReadingLists')

    fireEvent.click(button)
    await waitFor(() => expect(transport.calls(`GET /api/v2/cblSources/${source.id}/adoptionPreview`)).toHaveLength(1))
    expect(transport.calls(PREVIEW).map((request) => jsonBody<{ source_list_id: number }>(request))).toContainEqual(
      expect.objectContaining({ source_list_id: source.id }),
    )
  })
})
