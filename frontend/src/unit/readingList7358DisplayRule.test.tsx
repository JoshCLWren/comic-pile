import type { ComponentProps } from 'react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { SharedDefinitions } from '../components/readingLists/SharedDefinitions'
import { CblSourceHeading } from '../components/CblSourceHeading'
import { CblBrowseResults } from '../pages/CblBrowserPage/CblBrowseResults'
import {
  customCBLApi,
  type DefinitionSummary,
  type SharedDefinition,
} from '../services/api-custom-cbl'
import type { CBLCatalogBrowsePage, CBLSourceListDiscoveryItem } from '../services/api-cbl-sources'

const RAW = '[DC] [2021-2022] Supergirl_ Woman of Tomorrow by Tom King'
const TITLE = 'Supergirl: Woman of Tomorrow by Tom King'
const CONTEXT = 'DC · 2021–2022'
const GENERATED = 'Preserved from existing Reading Plan 20; owned issue references only.'

function definition(overrides: Partial<DefinitionSummary> = {}): DefinitionSummary {
  return {
    id: 71,
    definition_key: 'supergirl',
    name: RAW,
    description: null,
    mode: 'strict',
    revision: 'r1',
    is_authority: false,
    authority_user_id: 1,
    created_at: 'v1',
    updated_at: 'v1',
    entry_count: 2,
    adopter_count: 1,
    my_resolved_entry_count: 0,
    my_unresolved_reference_count: 0,
    source_cbl_source_list_id: null,
    source_path: `DC/Elseworlds/${RAW}.cbl`,
    ...overrides,
  }
}

function detailFor(item: DefinitionSummary): SharedDefinition {
  return {
    id: item.id,
    definition_key: item.definition_key,
    name: item.name,
    description: item.description ?? null,
    mode: item.mode,
    revision: item.revision,
    is_authority: item.is_authority,
    authority_user_id: item.authority_user_id,
    created_at: item.created_at,
    updated_at: item.updated_at,
    entry_count: item.entry_count,
    adopter_count: item.adopter_count,
    my_resolved_entry_count: item.my_resolved_entry_count,
    my_unresolved_reference_count: item.my_unresolved_reference_count,
    source_cbl_source_list_id: item.source_cbl_source_list_id,
    source_path: item.source_path,
    authored_fields: [],
    personal_fields: [],
    entries: [],
    unresolved_references: [],
    my_unresolved_references: [],
  }
}

function renderDefinitions(definitions: DefinitionSummary[]) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  vi.spyOn(customCBLApi, 'definitions').mockResolvedValue({
    definitions,
    next_page_token: null,
  })
  vi.spyOn(customCBLApi, 'definition').mockImplementation(async (id) => {
    const found = definitions.find((entry) => entry.id === id)
    if (!found) throw new Error('Missing definition fixture')
    return detailFor(found)
  })
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <SharedDefinitions discoveryQuery="" position="/reading-lists?view=discover" />
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

function browsePage(overrides: Partial<CBLCatalogBrowsePage> = {}): CBLCatalogBrowsePage {
  return {
    scope: 'folder',
    folder: '',
    query: null,
    breadcrumbs: [{ name: 'All shared reading lists', path: '' }],
    folders: [],
    items: [],
    page: 1,
    page_size: 50,
    total: 0,
    catalog_total: 0,
    total_pages: 0,
    has_next: false,
    has_previous: false,
    ...overrides,
  }
}

afterEach(() => {
  vi.restoreAllMocks()
})

describe('catalog display rule in results and preview (#7358)', () => {
  it('uses the same Supergirl title and context in Discover results while keeping personal names verbatim', async () => {
    const catalog = definition({ id: 71 })
    const personal = definition({
      id: 72,
      definition_key: 'my-list',
      name: '[DC] My_List',
      source_path: 'DC/My_List.cbl',
      description: 'My reading plan for winter',
    })
    renderDefinitions([catalog, personal])

    const imported = await screen.findByRole('article', { name: `${TITLE} · ${CONTEXT}` })
    expect(within(imported).getByRole('heading', { name: TITLE })).toBeVisible()
    expect(within(imported).getByText(CONTEXT)).toBeVisible()
    expect(within(imported).queryByText(RAW)).not.toBeInTheDocument()
    expect(within(imported).queryByText(/\[DC\]/)).not.toBeInTheDocument()

    const own = screen.getByRole('article', { name: '[DC] My_List' })
    expect(within(own).getByRole('heading', { name: '[DC] My_List' })).toBeVisible()
    expect(within(own).queryByText(CONTEXT)).not.toBeInTheDocument()

    // Display never rewrites the stored list names.
    expect(catalog.name).toBe(RAW)
    expect(personal.name).toBe('[DC] My_List')
  })

  it('opens the preview with the displayed title, keeps real notes and hides generated migration copy', async () => {
    const user = userEvent.setup()
    const catalog = definition({
      id: 71,
      description: 'A real reader note about this reading plan',
    })
    const generated = definition({
      id: 73,
      definition_key: 'astro',
      name: 'Astro City',
      source_path: 'DC/Astro City.cbl',
      description: GENERATED,
    })
    const personal = definition({
      id: 72,
      definition_key: 'my-list',
      name: '[DC] My_List',
      source_path: 'DC/My_List.cbl',
      description: 'My reading plan for winter',
    })
    renderDefinitions([catalog, generated, personal])

    const imported = await screen.findByRole('article', { name: `${TITLE} · ${CONTEXT}` })
    await user.click(within(imported).getByRole('button', { name: 'Preview' }))
    const preview = await screen.findByRole('dialog', { name: TITLE })
    expect(within(preview).getByText(CONTEXT)).toBeVisible()
    expect(await within(preview).findByText('A real reader note about this reading plan')).toBeVisible()
    expect(within(preview).queryByText(/Preserved from existing Reading Plan/)).not.toBeInTheDocument()

    await user.keyboard('{Escape}')
    await waitFor(() => expect(screen.queryByRole('dialog', { name: TITLE })).not.toBeInTheDocument())

    const astro = screen.getByRole('article', { name: 'Astro City' })
    await user.click(within(astro).getByRole('button', { name: 'Preview' }))
    const astroPreview = await screen.findByRole('dialog', { name: 'Astro City' })
    expect(await within(astroPreview).findByText('Strict order · 2 issues')).toBeVisible()
    expect(within(astroPreview).queryByText(/Preserved from existing Reading Plan/)).not.toBeInTheDocument()

    await user.keyboard('{Escape}')
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Astro City' })).not.toBeInTheDocument())

    const own = screen.getByRole('article', { name: '[DC] My_List' })
    await user.click(within(own).getByRole('button', { name: 'Preview' }))
    const ownPreview = await screen.findByRole('dialog', { name: '[DC] My_List' })
    expect(await within(ownPreview).findByText('My reading plan for winter')).toBeVisible()
  })

  it('never shows a raw path or custom-cbl: name and drops context for a tags-only name', async () => {
    const user = userEvent.setup()
    const customRef = definition({ id: 74, definition_key: 'ref', name: 'custom-cbl:42', source_path: 'custom-cbl:42' })
    const mirrorPath = definition({
      id: 76,
      definition_key: 'path',
      name: '/mnt/bigdata/CBL-ReadingLists/Alpha Flight.cbl',
      source_path: '/mnt/bigdata/CBL-ReadingLists/Alpha Flight.cbl',
    })
    const tagsOnly = definition({ id: 75, definition_key: 'tags', name: '[DC]', source_path: '[DC].cbl' })
    renderDefinitions([customRef, mirrorPath, tagsOnly])

    const custom = await screen.findByRole('article', { name: 'Custom Reading List' })
    expect(within(custom).getByRole('heading', { name: 'Custom Reading List' })).toBeVisible()
    const path = screen.getByRole('article', { name: 'Alpha Flight' })
    expect(within(path).getByRole('heading', { name: 'Alpha Flight' })).toBeVisible()
    const tags = screen.getByRole('article', { name: 'Shared Reading List' })
    expect(within(tags).getByRole('heading', { name: 'Shared Reading List' })).toBeVisible()
    expect(screen.queryByText(/custom-cbl:/)).not.toBeInTheDocument()
    expect(screen.queryByText(/\/mnt\//)).not.toBeInTheDocument()
    expect(screen.queryByText('[DC]')).not.toBeInTheDocument()
    expect(screen.queryByText('DC')).not.toBeInTheDocument()

    await user.click(within(tags).getByRole('button', { name: 'Preview' }))
    const preview = await screen.findByRole('dialog', { name: 'Shared Reading List' })
    expect(await within(preview).findByText('Strict order · 2 issues')).toBeVisible()
    expect(within(preview).queryByText('DC')).not.toBeInTheDocument()
  })

  it('shows the title and context secondary in catalog results and the source preview heading', () => {
    const source: CBLSourceListDiscoveryItem = {
      id: 7,
      name: RAW,
      source_path: `DC/Elseworlds/${RAW}.cbl`,
      source_repository: 'JoshCLWren/CBL-ReadingLists',
      declared_issue_count: 12,
      content_hash: 'hash-1',
      revision_sha: 'abcdef1234567890',
    }
    const props: ComponentProps<typeof CblBrowseResults> = {
      folder: '',
      submittedQuery: '',
      page: 1,
      browsePage: browsePage({ items: [source], total: 1 }),
      browseIsPending: false,
      browseIsPlaceholderData: false,
      browseStale: false,
      catalogError: null,
      isCommitting: false,
      resultCountText: '1 result',
      catalogTotal: 1,
      settledBrowsePage: null,
      firstShown: 1,
      lastShown: 1,
      resultCountPending: false,
      onClearSearch: vi.fn(),
      onRecoverCatalog: vi.fn(),
      onOpenFolder: vi.fn(),
      onOpenSource: vi.fn(),
      onOpenPage: vi.fn(),
    }
    render(<CblBrowseResults {...props} />)
    const row = screen.getByRole('button', { name: new RegExp(TITLE) })
    expect(row).toHaveTextContent(TITLE)
    expect(row).toHaveTextContent(CONTEXT)
    expect(row).not.toHaveTextContent('Supergirl_')
    expect(row).not.toHaveTextContent('[DC]')
    expect(source.name).toBe(RAW)

    render(
      <CblSourceHeading
        title={TITLE}
        context={CONTEXT}
        preview={null}
        ownedListId={null}
        ownedListName={null}
        choicesRestored={false}
      />,
    )
    expect(screen.getByRole('heading', { name: TITLE })).toBeVisible()
    expect(screen.getByText(CONTEXT)).toBeVisible()
  })
})
