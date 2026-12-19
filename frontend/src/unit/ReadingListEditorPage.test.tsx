import '../pages/CblBrowserPage'
import { fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { customCBLApi, type CustomCBL, type SharedDefinition } from '../services/api-custom-cbl'
import { SharedDefinitions } from '../components/readingLists/SharedDefinitions'
import { useSharedList, useSharedListLookup } from '../components/readingLists/sharedDefinitionQueries'
import { SharedDefinitionCheck } from '../components/readingLists/SharedDefinitionCheck'
import { SharedEditor } from '../components/readingLists/SharedEditor'
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import ReadingListEditorPage from '../pages/ReadingListEditorPage'
import { queryKeys } from '../query/queryKeys'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'

function renderAt(path: string) {
  return render(
    <MemoryRouter initialEntries={[path]}>
      <Routes>
        <Route path="/reading-lists/:id" element={<ReadingListEditorPage />} />
      </Routes>
    </MemoryRouter>,
  )
}

const ownedList12: CustomCBL = {
  id: 12, name: 'Fixture list twelve', description: '', mode: 'loose', issue_count: 1, updated_at: 'v1', created_at: 'v1', user_id: 1,
  // SAFETY: Type assertion is safe for test data
  entries: [{ id: 22, position: 0, issue_id: 55, thread_id: 6, series_name: 'Mapped', issue_number: '9', status: 'read', gate: 'none', skipped: false, checkpoint_target_issue_ids: [] as number[] }],
}

describe('ReadingListEditorPage', () => {
  let transport: ReadingListTransport

  beforeEach(() => {
    transport = installReadingListTransport({
      'GET /api/v2/reading-lists': () => ({ data: [{ id: 12, name: ownedList12.name, description: '', mode: 'loose', issue_count: 1, updated_at: 'v1' }] }),
      'GET /api/v2/reading-lists/12': () => ({ data: ownedList12 }),
      'GET /api/v2/reading-lists/12/reader': () => ({
        data: { entries: ownedList12.entries.map((entry) => ({ ...entry, availability: 'read', explanation: null })) },
      }),
      'GET /api/v2/reading-lists/12/abandonments': () => ({ data: { operations: [] } }),
      'GET /api/v2/reading-lists/12/replacement-snapshots/latest': () => ({ status: 404, data: { detail: 'No reversible replacement' } }),
      'POST /api/v2/queue-exclusions/status:check': () => ({ data: { excluded_thread_ids: [], active_thread_ids: [6] } }),
      'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
      'GET /api/v2/releases/sources': () => ({ data: [] }),
      'GET /api/v2/releases/sources/candidates': () => ({ data: { candidates: [] } }),
      'GET /api/v2/releases/sync/status': () => ({ data: {} }),
    })
  })

  afterEach(() => {
    const unhandled = transport.ledger.unhandled()
    transport.restore()
    expect(unhandled).toEqual([])
  })

  it('opens the owned Reading List in the existing editor', async () => {
    renderAt('/reading-lists/12')

    expect(screen.getByRole('heading', { name: 'Edit Reading List' })).toBeInTheDocument()
    // The real builder opens on list 12 and loads its entries.
    expect(await screen.findByLabelText('Custom CBL')).toHaveValue('12')
    expect(await screen.findByRole('button', { name: 'Show settings for Mapped #9' })).toBeInTheDocument()
  })

  it.each([
    ['a non-numeric id', '/reading-lists/not-a-list'],
    ['zero', '/reading-lists/0'],
    ['a fractional id', '/reading-lists/1.5'],
    ['an unsafe integer', '/reading-lists/9007199254740993'],
  ])('rejects %s instead of opening the editor', (_label, path) => {
    renderAt(path)

    expect(screen.getByRole('alert')).toHaveTextContent('Reading List not found.')
    expect(screen.queryByLabelText('Custom CBL')).not.toBeInTheDocument()
  })
})

const shared: SharedDefinition = {
  id: 42, name: 'Shared adventure', mode: 'loose', revision: 'r1', is_authority: true, authority_user_id: 1,
  definition_key: 'adventure', my_adoption_id: 11, my_custom_cbl_list_id: 7, adopter_count: 2, entry_count: 2,
  my_resolved_entry_count: 1, my_unresolved_reference_count: 1, updated_at: 'v1', created_at: 'v1',
  personal_fields: ['skipped'], authored_fields: ['mode'], unresolved_references: [],
  my_unresolved_references: [{
    id: 5, definition_id: 42, position: 0, external_issue_identity_id: 111,
    series_name: 'Lost', issue_number: '8', evidence: { definition_entry_id: 1 },
  }],
  entries: [111, 222].map((external_issue_identity_id, position) => ({
    id: position + 1, position, external_issue_identity_id, my_issue_id: position === 1 ? 55 : undefined,
    gate: 'hold', is_checkpoint: true, checkpoint_target_issue_ids: [],
  })),
}
const list: CustomCBL = {
  id: 7, name: shared.name, description: null, mode: 'loose', issue_count: 1, updated_at: 'v1', created_at: 'v1', user_id: 1,
  // SAFETY: Type assertion is safe for test data
  entries: [{ id: 22, position: 1, issue_id: 55, thread_id: 6, series_name: 'Mapped', issue_number: '9', status: 'read', gate: 'hold', skipped: true, checkpoint_target_issue_ids: [] as number[] }],
}

function Editor({ personal = list }: { personal?: CustomCBL }) {
  const result = useSharedList(7)
  return <SharedEditor shared={result} list={personal} disabled={false} />
}

/** Mirrors how CustomCBLBuilder gates the shared view for an open list. */
function EditorLookup() {
  const lookup = useSharedListLookup(7)
  return lookup.shared.summary
    ? <p>Shared editor</p>
    : <SharedDefinitionCheck lookup={lookup} disabled={false} />
}

describe('shared participation', () => {
  function setup(definition = shared, browser = false, personal = list) {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    const definitions = vi.spyOn(customCBLApi, 'definitions').mockResolvedValue({ definitions: [definition] })
    const sharedForList = vi.spyOn(customCBLApi, 'sharedDefinitionForList').mockResolvedValue({ definition })
    vi.spyOn(customCBLApi, 'definition').mockResolvedValue(definition)
    vi.spyOn(customCBLApi, 'overlaps').mockResolvedValue({ list_id: 7, updated_at: 'personal', decisions: [], candidate_volumes: [] })
    render(<QueryClientProvider client={client}><MemoryRouter>{browser ? <SharedDefinitions /> : <Editor personal={personal} />}</MemoryRouter></QueryClientProvider>)
    return { client, definitions, sharedForList }
  }

  it('reads the shared catalog only after the reader reveals it', async () => {
    const { definitions } = setup(shared, true)
    // Cold mount must stay inside the route request budgets (#4503): no catalog read.
    expect(definitions).not.toHaveBeenCalled()
    fireEvent.click(screen.getByRole('button', { name: 'Show shared lists' }))
    expect(await screen.findByRole('link', { name: 'Open my list' })).toHaveAttribute('href', '/reading-lists/7')
    await waitFor(() => expect(definitions).toHaveBeenCalled())
  })

  it('explains a duplicate source conflict without implying that retrying will help', async () => {
    const message = 'This source is already in your Reading Lists.'
    const adopt = vi.spyOn(customCBLApi, 'adopt').mockRejectedValue({
      response: { status: 409, data: { detail: { code: 'duplicate_source', message } } },
    })
    setup({ ...shared, my_adoption_id: null, my_custom_cbl_list_id: null, is_authority: false }, true)
    fireEvent.click(screen.getByRole('button', { name: 'Show shared lists' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Preview' }))
    const preview = await screen.findByRole('dialog', { name: shared.name })
    fireEvent.click(await within(preview).findByRole('button', { name: 'Add to my reading lists' }))
    const confirm = await screen.findByRole('dialog', { name: 'Add to my reading lists?' })
    fireEvent.click(within(confirm).getByRole('button', { name: 'Add to my reading lists' }))
    expect(await within(preview).findByRole('alert')).toHaveTextContent(message)
    expect(adopt).toHaveBeenCalledExactlyOnceWith(42)
    expect(screen.queryByRole('link', { name: 'Open my list' })).not.toBeInTheDocument()
  })

  it('shows Following and Open my list without removal from discovery', async () => {
    const remove = vi.spyOn(customCBLApi, 'removeAdoption').mockResolvedValue(undefined)
    setup(shared, true)
    fireEvent.click(screen.getByRole('button', { name: 'Show shared lists' }))
    expect(await screen.findByText('Following')).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'Open my list' })).toHaveAttribute('href', '/reading-lists/7')
    expect(screen.queryByRole('button', { name: /Remove|Adopt|Preview/ })).not.toBeInTheDocument()
    expect(remove).not.toHaveBeenCalled()
  })

  it('keeps unmapped positions, personal progress and permission boundaries visible', async () => {
    setup({ ...shared, is_authority: false })
    const order = await screen.findByRole('list', { name: 'Shared order' })
    expect(order.children[0]).toHaveTextContent('Unresolved: Lost #8')
    expect(order.children[1]).toHaveTextContent('Mapped #9 · read · Skipped · Gate: hold · Checkpoint')
    expect(screen.getByLabelText('Skip Mapped #9')).toBeChecked()
    expect(screen.queryByText('Save shared definition')).not.toBeInTheDocument()
  })

  it('keeps shared template changes out of personal order and preserves source identities', async () => {
    const [unresolved, mapped] = shared.entries
    // SAFETY: Type assertion is safe for test data
    const personal = { ...list, mode: 'strict' as const, entries: [
      ...list.entries,
      { ...list.entries[0]!, id: 23, issue_id: 56, series_name: 'Personal only', issue_number: '10' },
    ] }
    const template: SharedDefinition = {
      ...shared,
      source_cbl_source_list_id: 9201,
      entries: [
        { ...mapped!, position: 0 },
        { ...unresolved!, id: 3, position: 1, external_issue_identity_id: 333 },
      ],
    }
    const preview = {
      target_list_id: 7, target_list_name: list.name, source_list_id: 9201,
      content_hash: 'hash', revision_sha: 'source-rev', expected_updated_at: list.updated_at,
      before: [], omitted_manual_issue_ids: [], unresolved_count: 0, adoption_entries: [], overlap_decisions: {},
      after: [
        { issue_id: 56, external_issue_identity_id: 444, position: 0, series_name: 'New source', issue_number: '10', gate: 'none', skipped: false, is_checkpoint: false },
        { issue_id: 55, external_issue_identity_id: 222, position: 1, series_name: 'Mapped', issue_number: '9', gate: 'hold', skipped: false, is_checkpoint: false },
      ],
    }
    const edit = vi.spyOn(customCBLApi, 'editDefinition').mockResolvedValue({ definition: template, propagated_adoption_count: 0 })
    setup(template, false, personal)
    const order = await screen.findByRole('list', { name: 'Shared order' })
    expect(order.children[0]).toHaveTextContent('Mapped #9 · read · Skipped')
    expect(order.children[1]).toHaveTextContent('Template entry 2 (no personal match)')
    expect(order.children[1]).not.toHaveTextContent(/Personal only|Lost|read|Skipped/)
    expect(screen.getByLabelText('My reading order')).toHaveValue('strict')
    expect(screen.getByLabelText('Default for new adoptions')).toHaveValue('loose')

    const capture = vi.fn((_blob: Blob) => 'blob:template-order')
    vi.stubGlobal('URL', Object.assign(class extends URL {}, {
      createObjectURL: capture, revokeObjectURL: vi.fn(),
    }))
    const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {})
    try {
      fireEvent.click(screen.getByRole('button', { name: 'Export shared order and my mapping' }))
      const blob = capture.mock.calls[0]![0]
      const exported = await new Promise<string>((resolve, reject) => {
        const reader = new FileReader()
        reader.onload = () => resolve(String(reader.result))
        reader.onerror = () => reject(reader.error)
        reader.readAsText(blob)
      })
      expect(JSON.parse(exported).entries).toEqual([
        expect.objectContaining({ my_issue_id: 55, status: 'read', skipped: true }),
        expect.objectContaining({ my_issue_id: null, status: 'unresolved', skipped: false }),
      ])
    } finally {
      click.mockRestore()
      vi.unstubAllGlobals()
    }

    const previewTransport = installReadingListTransport({
      'POST /api/v2/reading-lists/7/replacements:preview': () => ({ data: preview }),
    })
    try {
      fireEvent.click(screen.getByRole('button', { name: 'Preview replacement from linked source' }))
      fireEvent.click(await screen.findByRole('button', { name: 'Use reviewed order' }))
      fireEvent.click(screen.getByRole('button', { name: 'Save shared definition' }))
      await waitFor(() => expect(edit).toHaveBeenCalledWith(42, expect.objectContaining({
        expected_revision: 'r1',
        entries: [
          expect.objectContaining({ issue_id: 56, external_issue_identity_id: 444 }),
          expect.objectContaining({ issue_id: 55, external_issue_identity_id: 222 }),
        ],
      })))
      const [request] = previewTransport.calls('POST /api/v2/reading-lists/7/replacements:preview')
      expect(request && JSON.parse(request.body ?? 'null')).toEqual({
        source_list_id: 9201, series_decisions: {}, entry_decisions: {},
      })
      expect(previewTransport.ledger.unhandled()).toEqual([])
    } finally {
      previewTransport.restore()
    }
  })

  it('lets a non-author save personal mode only after reviewing the exact waiting changes', async () => {
    const change = {
      issue_id: 55, issue_name: 'Mapped #9',
      before_issue_ids: [], before_issue_names: [],
      after_issue_ids: [54], after_issue_names: ['Earlier #8'],
    }
    const update = vi.spyOn(customCBLApi, 'update')
      .mockRejectedValueOnce({ isAxiosError: true, response: { status: 409, data: { detail: {
        code: 'reading_list_predecessor_confirmation_required', predecessor_changes: [change],
      } } } })
      .mockResolvedValueOnce({
        ...list, mode: 'strict', updated_at: 'v2',
        entries: list.entries.map((entry) => ({
          ...entry,
          is_checkpoint: entry.is_checkpoint ?? false,
          checkpoint_target_issue_ids: entry.checkpoint_target_issue_ids ?? [],
        })),
      })
    const authored = vi.spyOn(customCBLApi, 'editDefinition')
    authored.mockClear()
    const { client } = setup({ ...shared, is_authority: false })
    const select = await screen.findByLabelText('My reading order')
    expect(select).toHaveValue('loose')
    expect(screen.queryByLabelText('Default for new adoptions')).not.toBeInTheDocument()
    fireEvent.change(select, { target: { value: 'strict' } })
    expect(update).not.toHaveBeenCalled()
    fireEvent.click(screen.getByRole('button', { name: 'Save my reading order' }))

    const dialog = await screen.findByRole('dialog', { name: 'Confirm personal order changes' })
    expect(dialog).toHaveTextContent('Mapped #9 now waits on Earlier #8.')
    expect(update).toHaveBeenCalledTimes(1)
    const [target, original] = update.mock.calls[0]!
    expect(target).toBe(7)
    expect(original).toMatchObject({
      mode: 'strict', expected_updated_at: 'v1', issue_ids: [55],
      entry_intents: { 55: { gate: 'hold', skipped: true } },
    })
    expect(original.confirmed_predecessor_changes).toBeUndefined()
    fireEvent.click(within(dialog).getByRole('button', { name: 'Confirm and save' }))
    expect(await screen.findByText('My reading order saved.')).toBeInTheDocument()
    expect(update).toHaveBeenNthCalledWith(2, 7, { ...original, confirmed_predecessor_changes: [change] })
    expect(client.getQueryData(queryKeys.customCBLs.detail(7))).toMatchObject({ mode: 'strict', updated_at: 'v2' })
    expect(authored).not.toHaveBeenCalled()
  })

  it('fences authored drafts and explains HTTP 403', async () => {
    const edit = vi.spyOn(customCBLApi, 'editDefinition').mockRejectedValue({ response: { status: 403 } })
    setup()
    fireEvent.change(await screen.findByLabelText('Name'), { target: { value: 'Revised' } })
    fireEvent.click(screen.getAllByText('Move down')[0])
    fireEvent.click(screen.getByText('Save shared definition'))
    expect(await screen.findByRole('alert')).toHaveTextContent(/permission/)
    expect(edit).toHaveBeenCalledWith(42, { expected_revision: 'r1', name: 'Revised', mode: 'loose', description: undefined,
      entries: [222, 111].map(external_issue_identity_id => ({ external_issue_identity_id, gate: 'hold', is_checkpoint: true, checkpoint_target_issue_ids: [] })) })
    expect(screen.getByLabelText('Name')).toHaveValue('Revised')
  })

  it('keeps draft and shows exact issue-ID before/after diff on HTTP 409 before fresh consent', async () => {
    const latest: SharedDefinition = { ...shared, revision: 'r2', entries: [
      { id: 1, position: 0, external_issue_identity_id: 333, gate: 'hold', is_checkpoint: true, checkpoint_target_issue_ids: [] },
      { id: 2, position: 1, external_issue_identity_id: 222, gate: 'hold', is_checkpoint: true, checkpoint_target_issue_ids: [] },
    ] }
    const edit = vi.spyOn(customCBLApi, 'editDefinition').mockRejectedValue({ response: { status: 409 } })
    const client = new QueryClient({ defaultOptions: { queries: { retry: false, refetchOnWindowFocus: false, refetchInterval: false } } })
    vi.spyOn(customCBLApi, 'sharedDefinitionForList').mockResolvedValue({ definition: shared })
    const getDefinition = vi.spyOn(customCBLApi, 'definition')
    // Mock call history is not reset between tests, so key off a per-test
    // counter: first detail fetch in this test is the loaded `shared`
    // revision; the 409 handler's refetch must return `latest`.
    let definitionCalls = 0
    getDefinition.mockClear()
    getDefinition.mockImplementation(async () => (definitionCalls++ === 0 ? shared : latest))
    vi.spyOn(customCBLApi, 'overlaps').mockResolvedValue({ list_id: 7, updated_at: 'personal', decisions: [], candidate_volumes: [] })
    render(<QueryClientProvider client={client}><MemoryRouter><Editor /></MemoryRouter></QueryClientProvider>)

    fireEvent.change(await screen.findByLabelText('Name'), { target: { value: 'Revised' } })
    fireEvent.click(screen.getAllByText('Move down')[0])
    fireEvent.click(screen.getByText('Save shared definition'))
    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent('before/after')
    expect(alert).toHaveTextContent('222, 111')
    expect(alert).toHaveTextContent('333, 222')
    expect(screen.getByRole('list', { name: 'Predecessor diff' })).toHaveTextContent(/before issue ID 222/)
    expect(edit).toHaveBeenCalledWith(42, { expected_revision: 'r1', name: 'Revised', mode: 'loose', description: undefined,
      entries: [222, 111].map(external_issue_identity_id => ({ external_issue_identity_id, gate: 'hold', is_checkpoint: true, checkpoint_target_issue_ids: [] })) })
    expect(screen.getByLabelText('Name')).toHaveValue('Revised')
    expect(screen.getByText('Save shared definition')).toBeDisabled()
    fireEvent.click(screen.getByRole('button', { name: /reviewed the diff and consent to reapply/i }))
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
    expect(screen.getByText('Save shared definition')).not.toBeDisabled()
    edit.mockResolvedValueOnce({ definition: { ...latest, revision: 'r3' }, propagated_adoption_count: 1 })
    fireEvent.click(screen.getByText('Save shared definition'))
    await waitFor(() => expect(edit).toHaveBeenLastCalledWith(42, expect.objectContaining({ expected_revision: 'r2', name: 'Revised' })))
    expect(getDefinition).toHaveBeenCalledWith(42)
  })

  it('reads no catalog page for the shared view until the reader asks', async () => {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    const definitions = vi.spyOn(customCBLApi, 'definitions').mockResolvedValue({ definitions: [shared] })
    const sharedForList = vi.spyOn(customCBLApi, 'sharedDefinitionForList').mockResolvedValue({ definition: shared })
    vi.spyOn(customCBLApi, 'definition').mockResolvedValue(shared)
    render(<QueryClientProvider client={client}><MemoryRouter><EditorLookup /></MemoryRouter></QueryClientProvider>)

    expect(screen.getByRole('button', { name: 'Check for a shared definition' })).toBeInTheDocument()
    expect(definitions).not.toHaveBeenCalled()
    expect(sharedForList).not.toHaveBeenCalled()
    fireEvent.click(screen.getByRole('button', { name: 'Check for a shared definition' }))
    expect(await screen.findByText('Shared editor')).toBeInTheDocument()
    await waitFor(() => expect(sharedForList).toHaveBeenCalledWith(7))
    expect(definitions).not.toHaveBeenCalled()
  })

  it('resolves an adoption from an already-read catalog without a reader action', async () => {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Number.POSITIVE_INFINITY } } })
    client.setQueryData(queryKeys.customCBLs.definitions, { pages: [{ definitions: [shared], next_page_token: null }], pageParams: [null] })
    const definitions = vi.spyOn(customCBLApi, 'definitions').mockResolvedValue({ definitions: [shared] })
    const sharedForList = vi.spyOn(customCBLApi, 'sharedDefinitionForList').mockResolvedValue({ definition: shared })
    vi.spyOn(customCBLApi, 'definition').mockResolvedValue(shared)
    render(<QueryClientProvider client={client}><MemoryRouter><EditorLookup /></MemoryRouter></QueryClientProvider>)

    // The reader arrived from discovery, so the shared view opens without a
    // second click and without a cold-load catalog request: one bounded
    // exact-ID lookup replaces any catalog paging.
    expect(await screen.findByText('Shared editor')).toBeInTheDocument()
    expect(definitions).not.toHaveBeenCalled()
    await waitFor(() => expect(sharedForList).toHaveBeenCalledTimes(1))
  })

  it('resolves a deep-linked list by exact ID without loading catalog pages', async () => {
    const { definitions, sharedForList } = setup()
    expect(await screen.findByRole('list', { name: 'Shared order' })).toBeInTheDocument()
    expect(definitions).not.toHaveBeenCalled()
    expect(sharedForList).toHaveBeenCalledTimes(1)
    expect(sharedForList).toHaveBeenCalledWith(7)
  })

  it('states explicit absence for an unlinked legacy list instead of a shared identity', async () => {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    vi.spyOn(customCBLApi, 'sharedDefinitionForList').mockResolvedValue({ definition: null })
    const definition = vi.spyOn(customCBLApi, 'definition').mockResolvedValue(shared)
    render(<QueryClientProvider client={client}><MemoryRouter><EditorLookup /></MemoryRouter></QueryClientProvider>)

    fireEvent.click(screen.getByRole('button', { name: 'Check for a shared definition' }))
    expect(await screen.findByText('This list is not linked to a shared definition.')).toBeInTheDocument()
    expect(definition).not.toHaveBeenCalled()
  })
})

describe('Reading List discovery', () => {
  it('searches both catalogs on submit and links a stable source and adoption without writes', async () => {
    const sources = await import('../services/api-cbl-sources')
    const browse = vi.spyOn(sources.cblSourcesApi, 'browse').mockImplementation(async (options = {}) => ({
      scope: options.query ? 'search' : 'folder', folder: '', query: options.query || null,
      breadcrumbs: [], folders: [], items: options.query ? [{
        id: 91, name: 'Omega fork', source_path: 'Marvel/Omega.cbl', source_repository: 'JoshCLWren/CBL-ReadingLists',
        declared_issue_count: 3, content_hash: 'hash', revision_sha: 'abc',
      }] : [], page: 1, total: options.query ? 1 : 0, catalog_total: 90, page_size: 50, total_pages: 1, has_next: false, has_previous: false,
    }))
    const catalog = vi.spyOn(customCBLApi, 'definitions').mockImplementation(async (_, q) => ({
      definitions: q ? [{ ...shared, name: 'Omega adapted', source_cbl_source_list_id: 91 }] : [shared],
    }))
    const adopt = vi.spyOn(customCBLApi, 'adopt')
    const commit = vi.spyOn(sources.cblSourcesApi, 'commitSource')
    vi.spyOn(customCBLApi, 'list').mockResolvedValue([])
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    render(<QueryClientProvider client={client}><MemoryRouter initialEntries={['/reading-lists']}>
      <ReadingListEditorPage />
    </MemoryRouter></QueryClientProvider>)
    expect(screen.getByRole('link', { name: 'Following' })).toHaveAttribute('aria-current', 'page')
    expect(catalog).not.toHaveBeenCalled()
    expect(browse).not.toHaveBeenCalled()
    fireEvent.click(screen.getByRole('link', { name: 'Discover' }))
    const input = await screen.findByLabelText('Search reading lists')
    fireEvent.change(input, { target: { value: ' Omega ' } })
    fireEvent.click(screen.getByRole('button', { name: 'Search' }))
    // The shared panel starts collapsed (#7355 / A2): reveal it before reading
    // the catalog-backed source link and adoption.
    fireEvent.click(screen.getByRole('button', { name: 'Show shared lists' }))
    expect(await screen.findByRole('link', { name: 'Omega fork' })).toHaveAttribute('href', '/reading-lists?view=discover&q=Omega&list=91')
    expect(await screen.findByRole('link', { name: 'Open my list' })).toHaveAttribute('href', '/reading-lists/7')
    expect(browse).toHaveBeenLastCalledWith({ folder: '', query: 'Omega', page: 1, pageSize: 50 })
    expect(catalog).toHaveBeenLastCalledWith(undefined, 'Omega')
    expect(adopt).not.toHaveBeenCalled()
    expect(commit).not.toHaveBeenCalled()
  })

  it('preserves Discover deep links, search and back position through source detail', async () => {
    const sources = await import('../services/api-cbl-sources')
    const { readingGraphApi } = await import('../services/api-reading-graph')
    const { browsePage, preview, source, sourceDetail } = await import('./CblBrowserPage.fixture-data')
    const { withoutOverlap } = await import('./readingGraphFixture')
    const browse = vi.spyOn(sources.cblSourcesApi, 'browse').mockResolvedValue(browsePage({
      scope: 'search', query: 'Omega', page: 2, items: [{ ...source, id: 7 }], total: 1,
    }))
    const detail = vi.spyOn(sources.cblSourcesApi, 'detail').mockResolvedValue(sourceDetail(7))
    vi.spyOn(sources.cblSourcesApi, 'preview').mockResolvedValue(preview({ source: { source_list_id: 7 } }))
    vi.spyOn(sources.cblSourcesApi, 'readingListRelationships').mockResolvedValue({
      source_id: 7, source_revision_sha: 'abcdef1234567890', source_occurrence_count: 2, relationships: [],
    })
    vi.spyOn(readingGraphApi, 'preview').mockResolvedValue(withoutOverlap())
    vi.spyOn(customCBLApi, 'definitions').mockResolvedValue({ definitions: [] })
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    function LocationProbe() {
      const location = useLocation()
      return <output data-testid="discover-location">{location.pathname}{location.search}</output>
    }
    render(
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={['/reading-lists?view=discover&q=Omega&page=2&list=7']}>
          <LocationProbe />
          <ReadingListEditorPage />
        </MemoryRouter>
      </QueryClientProvider>,
    )

    const back = await screen.findByRole('link', { name: 'Back to results' })
    expect(back).toHaveAttribute('href', '/reading-lists?view=discover&q=Omega&page=2')
    expect(await screen.findByTestId('cbl-source-detail')).toHaveTextContent('Ultimate Reading Order')
    expect(screen.getByTestId('discover-location')).toHaveTextContent('/reading-lists?view=discover&q=Omega&page=2&list=7')
    await waitFor(() => {
      expect(browse).toHaveBeenCalledWith({ folder: '', query: 'Omega', page: 2, pageSize: 50 })
    })
    expect(detail).toHaveBeenCalledWith(7, { offset: 0, limit: 200 })

    fireEvent.click(back)
    await waitFor(() => expect(screen.queryByTestId('cbl-source-detail')).not.toBeInTheDocument())
    const location = screen.getByTestId('discover-location').textContent ?? ''
    expect(location).toBe('/reading-lists?view=discover&q=Omega&page=2')
    expect(screen.getByLabelText('Search reading lists')).toHaveValue('Omega')
  })
})

describe('Reading List view tabs', () => {
  it.each([
    ['/reading-lists', 'Following', 'Discover'],
    ['/reading-lists?view=discover', 'Discover', 'Following'],
  ])('styles the active tab at %s through the aria-current value it renders', (path, active, inactive) => {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    render(<QueryClientProvider client={client}><MemoryRouter initialEntries={[path]}><ReadingListEditorPage /></MemoryRouter></QueryClientProvider>)

    const activeLink = screen.getByRole('link', { name: active })
    expect(activeLink).toHaveAttribute('aria-current', 'page')
    expect(activeLink.className).toContain('aria-[current=page]:underline')
    // A bare `aria-current:` variant compiles to [aria-current="true"], which these links never render.
    expect(activeLink.className).not.toMatch(/\baria-current:(?!\[)/)
    expect(screen.getByRole('link', { name: inactive })).not.toHaveAttribute('aria-current')
  })
})
