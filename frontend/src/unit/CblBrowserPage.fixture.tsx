import { LocationProbe, HistoryBackProbe } from './CblBrowserPage.fixture-components'
import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import type { PropsWithChildren } from 'react'
import { beforeEach, expect, vi } from 'vitest'

// The browser page uses the source-linked commit; older assertions name the
// deprecated alias. Both names share one mock so existing coverage keeps
// exercising the real commit call site without weakening its assertions.
const { adoptionCommitMock } = vi.hoisted(() => ({ adoptionCommitMock: vi.fn() }))
import CblBrowserPage from '../pages/CblBrowserPage'
import { cblSourcesApi } from '../services/api-cbl-sources'
import { customCBLApi } from '../services/api-custom-cbl'
import { globalCblDefinitionsApi } from '../services/api-global-cbl-definitions'
import { readingGraphApi } from '../services/api-reading-graph'
import type {
  CBLAdoptionPreview,
  CBLAdoptionPreviewEntry,
  CBLCatalogBrowsePage,
  CBLSourceListDiscoveryItem,
} from '../services/api-cbl-sources'
import { applyCommittedCblAdoption } from '../query/cacheEffects'
import type {
  GlobalCblAdoption,
  GlobalCblDefinitionSummary,
} from '../services/api-global-cbl-definitions'
import { cast } from '../utils/cast'
import {
  MISTER_MIRACLE_OVERLAP,
  SECOND_MISTER_MIRACLE_OVERLAP,
  withoutOverlap,
} from './readingGraphFixture'

vi.mock('../services/api-cbl-sources', () => ({
  cblSourcesApi: {
    discover: vi.fn(),
    browse: vi.fn(),
    preview: vi.fn(),
    plan: vi.fn(),
    commit: vi.fn(),
    commitSource: adoptionCommitMock,
    commitNew: adoptionCommitMock,
    compare: vi.fn(),
    findByComicvineIssue: vi.fn(),
    readingListCandidates: vi.fn(),
    detail: vi.fn().mockResolvedValue({
      id: 7,
      name: 'Ultimate Reading Order',
      source_path: 'Marvel/Ultimate.cbl',
      source_repository: 'JoshCLWren/CBL-ReadingLists',
      source_ref: 'JoshCLWren/CBL-ReadingLists:Marvel/Ultimate.cbl',
      declared_issue_count: 2,
      content_hash: 'hash-1',
      revision_sha: 'abcdef1234567890',
      entries_total: 2,
      entries_offset: 0,
      entries_limit: 200,
      entries: [
        {
          position: 1,
          series_name: 'Ultimate Spider-Man',
          issue_number: '1',
          volume_year: null,
          publication_year: null,
          comicvine_issue_id: '4000-1',
          comicvine_volume_id: '4000-vol-1',
        },
        {
          position: 2,
          series_name: 'Ultimate Spider-Man',
          issue_number: '2',
          volume_year: null,
          publication_year: null,
          comicvine_issue_id: '4000-2',
          comicvine_volume_id: '4000-vol-1',
        },
      ],
    }),
  },
}))

vi.mock('../services/api-reading-graph', () => ({
  readingGraphApi: {
    preview: vi.fn(),
  },
}))

vi.mock('../services/api-custom-cbl', () => ({
  customCBLApi: {
    get: vi.fn(),
  },
}))

vi.mock('../services/api-global-cbl-definitions', () => ({
  globalCblDefinitionsApi: {
    list: vi.fn(),
    get: vi.fn(),
    adopt: vi.fn(),
    removeAdoption: vi.fn(),
    edit: vi.fn(),
  },
}))

vi.mock('../query/cacheEffects', () => ({
  applyCommittedCblAdoption: vi.fn(),
}))

export const mockBrowse = cast<ReturnType<typeof vi.fn>>(cblSourcesApi.browse)
export const mockPreview = cast<ReturnType<typeof vi.fn>>(cblSourcesApi.preview)
export const mockPlan = cast<ReturnType<typeof vi.fn>>(cblSourcesApi.plan)
export const mockCommit = cast<ReturnType<typeof vi.fn>>(cblSourcesApi.commit)
export const mockCommitSource = cast<ReturnType<typeof vi.fn>>(adoptionCommitMock)
export const mockCommitNew = cast<ReturnType<typeof vi.fn>>(adoptionCommitMock)
export const mockGraphPreview = cast<ReturnType<typeof vi.fn>>(readingGraphApi.preview)
export const mockGetOwnedList = cast<ReturnType<typeof vi.fn>>(customCBLApi.get)
export const mockApplyCommitted = cast<ReturnType<typeof vi.fn>>(applyCommittedCblAdoption)
export const mockGlobalList = cast<ReturnType<typeof vi.fn>>(globalCblDefinitionsApi.list)
export const mockGlobalAdopt = cast<ReturnType<typeof vi.fn>>(globalCblDefinitionsApi.adopt)
export const mockGlobalRemove = cast<ReturnType<typeof vi.fn>>(globalCblDefinitionsApi.removeAdoption)

export const queryClient = new QueryClient({
  defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
})

function queryWrapper({ children }: PropsWithChildren) {
  return <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
}

export function renderPage(initialEntry = '/cbl-sources') {
  return render(
    <MemoryRouter initialEntries={[initialEntry]}>
      <Routes>
        <Route
          path="/cbl-sources"
          element={
            <>
              <CblBrowserPage />
              <LocationProbe />
              <HistoryBackProbe />
            </>
          }
        />
        <Route path="/reading-lists/:id" element={<LocationProbe />} />
      </Routes>
    </MemoryRouter>,
    { wrapper: queryWrapper },
  )
}

export const source: CBLSourceListDiscoveryItem = {
  id: 7,
  name: 'Ultimate Universe',
  source_path: 'Ultimate.cbl',
  source_repository: 'JoshCLWren/CBL-ReadingLists',
  declared_issue_count: 4,
  content_hash: 'hash-1',
  revision_sha: 'abcdef1234567890',
}

export function browsePage(overrides: Partial<CBLCatalogBrowsePage> = {}): CBLCatalogBrowsePage {
  return {
    scope: 'folder',
    folder: '',
    query: null,
    breadcrumbs: [{ name: 'All CBLs', path: '' }],
    folders: [],
    items: [],
    page: 1,
    page_size: 50,
    total: 0,
    catalog_total: overrides.total ?? 0,
    total_pages: 0,
    has_next: false,
    has_previous: false,
    ...overrides,
  }
}

/** A search-scope page containing the shared source fixture. */
export function searchPage(term = 'ultimate', items = [source]): CBLCatalogBrowsePage {
  return browsePage({
    scope: 'search',
    query: term,
    breadcrumbs: [{ name: 'All CBLs', path: '' }],
    items,
    total: items.length,
    total_pages: items.length > 0 ? 1 : 0,
  })
}

export function entry(overrides: Partial<CBLAdoptionPreviewEntry>): CBLAdoptionPreviewEntry {
  return {
    cbl_position: 1,
    cbl_entry_id: 101,
    series_name: 'Ultimate Spider-Man',
    issue_number: '1',
    series_group_id: 'group-1',
    volume_year: null,
    publication_year: null,
    adoption_class: 'existing',
    adoption_decision: 'included_existing',
    adopted: true,
    comicvine_issue_id: '4000-1',
    comicvine_series_id: null,
    series_provider: 'comicvine',
    series_external_id: null,
    resolved_issue_id: 11,
    canonical_issue_id: 11,
    read_status: 'unread',
    read_at: null,
    resolution_status: 'resolved_via_comicvine_canonical',
    is_duplicate_identity: false,
    ...overrides,
  }
}

export function preview(overrides?: {
  entries?: CBLAdoptionPreviewEntry[]
  summary?: Partial<CBLAdoptionPreview['summary']>
  source?: Partial<CBLAdoptionPreview['source']>
}): CBLAdoptionPreview {
  const entries = overrides?.entries ?? [
    entry({}),
    entry({
      cbl_position: 2,
      cbl_entry_id: 102,
      issue_number: '2',
      adoption_class: 'missing_importable',
      adoption_decision: 'would_create_missing',
      adopted: true,
      resolved_issue_id: null,
      canonical_issue_id: null,
      resolution_status: 'no_owned_issue_for_comicvine_id',
    }),
  ]
  return {
    source: {
      source_list_id: 7,
      source_repository: 'JoshCLWren/CBL-ReadingLists',
      source_path: 'Ultimate.cbl',
      content_hash: 'hash-1',
      revision_sha: 'abcdef1234567890',
      ...overrides?.source,
    },
    total_positions: entries.length,
    entries,
    summary: {
      reused_existing_count: 1,
      missing_would_create_count: 1,
      excluded_count: 0,
      unresolved_count: 0,
      awaiting_opt_in_count: 0,
      final_adopted_count: 2,
      final_adopted_order: [1, 2],
      reused_existing_positions: [1],
      missing_would_create_positions: [2],
      excluded_positions: [],
      unresolved_positions: [],
      awaiting_opt_in_positions: [],
      ...overrides?.summary,
    },
  }
}

beforeEach(() => {
  vi.clearAllMocks()
  queryClient.clear()
  localStorage.clear()
  mockGraphPreview.mockResolvedValue(withoutOverlap())
  mockBrowse.mockResolvedValue(browsePage())
  // Shared definitions default to an empty discovery page, so tests about the
  // catalog exercise their own state instead of the definition error alert.
  mockGlobalList.mockResolvedValue({ definitions: [], next_page_token: null })
  mockGetOwnedList.mockReset()
})

/** One shared definition summary, defaulting to a definition this reader has not adopted. */
export function globalDefinition(
  overrides: Partial<GlobalCblDefinitionSummary> = {},
): GlobalCblDefinitionSummary {
  return {
    id: 77,
    definition_key: 'def-1',
    name: 'Shared Def',
    description: 'A shared order',
    mode: 'strict',
    authority_user_id: 1,
    is_authority: false,
    authority_custom_cbl_list_id: null,
    source_cbl_source_list_id: null,
    source_revision_sha: null,
    source_content_hash: null,
    revision: '2026-01-01T00:00:00Z',
    created_at: '2026-01-01T00:00:00Z',
    updated_at: '2026-01-01T00:00:00Z',
    entry_count: 2,
    adopter_count: 1,
    my_adoption_id: null,
    my_custom_cbl_list_id: null,
    my_resolved_entry_count: 0,
    my_unresolved_reference_count: 0,
    ...overrides,
  }
}

/** One adoption result for the default shared definition. */
export function globalAdoptionResult(
  overrides: Partial<GlobalCblAdoption> = {},
): GlobalCblAdoption {
  return {
    definition_id: 77,
    adoption_id: 55,
    custom_cbl_list_id: 900,
    already_adopted: false,
    participation: {
      id: 900,
      name: 'Shared Def',
      description: 'A shared order',
      mode: 'strict',
      issue_count: 2,
      entries: [],
    },
    my_unresolved_references: [],
    ...overrides,
  }
}

export async function searchFor(user: ReturnType<typeof userEvent.setup>, term = 'ultimate') {
  mockBrowse.mockResolvedValue(searchPage(term))
  await user.type(screen.getByLabelText('Search source lists'), term)
  await user.click(screen.getByRole('button', { name: 'Search' }))
  await waitFor(() => {
    expect(screen.getByRole('button', { name: /Ultimate Universe/ })).toBeInTheDocument()
  })
}

export async function selectSource(user: ReturnType<typeof userEvent.setup>, p = preview()) {
  mockPreview.mockResolvedValue(p)
  await user.click(screen.getByRole('button', { name: /Ultimate Universe/ }))
  await waitFor(() => {
    expect(screen.getByRole('heading', { name: 'Ultimate Universe' })).toBeInTheDocument()
  })
}

export async function confirmAdd(user: ReturnType<typeof userEvent.setup>) {
  await user.click(screen.getByRole('button', { name: 'Add this reading order' }))
  await user.click(screen.getByRole('button', { name: 'Add reading order' }))
}

export async function openChecklist(user: ReturnType<typeof userEvent.setup>) {
  await user.click(screen.getByRole('button', { name: 'Customize' }))
}

export async function expandVolume(
  user: ReturnType<typeof userEvent.setup>,
  label: string,
): Promise<void> {
  await user.click(screen.getByRole('button', { name: `Show issues for ${label}` }))
}

