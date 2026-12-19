import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { SharedDefinitions } from '../components/readingLists/SharedDefinitions'
import {
  customCBLApi,
  type DefinitionSummary,
  type SharedDefinition,
} from '../services/api-custom-cbl'
import { cblSourcesApi, type CBLSourceReadingListRelationship } from '../services/api-cbl-sources'
import { queryKeys } from '../query/queryKeys'

type AdoptResult = Awaited<ReturnType<typeof customCBLApi.adopt>>

function summary(overrides: Partial<DefinitionSummary> = {}): DefinitionSummary {
  return {
    id: 42,
    definition_key: 'omega',
    name: 'Omega adapted',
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
    ...overrides,
  }
}

function detail(overrides: Partial<SharedDefinition> = {}): SharedDefinition {
  return {
    id: 42,
    definition_key: 'omega',
    name: 'Omega adapted',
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
    authored_fields: ['mode'],
    personal_fields: ['skipped'],
    entries: [
      {
        id: 1,
        position: 0,
        issue_id: 55,
        external_issue_identity_id: 111,
        is_checkpoint: false,
        checkpoint_target_issue_ids: [],
        gate: 'none',
      },
      {
        id: 2,
        position: 1,
        issue_id: null,
        external_issue_identity_id: 222,
        is_checkpoint: true,
        checkpoint_target_issue_ids: [],
        gate: 'hold',
      },
    ],
    unresolved_references: [
      {
        id: 5,
        definition_id: 42,
        custom_cbl_list_id: null,
        position: 1,
        external_issue_identity_id: 222,
        external_series_identity_id: null,
        series_name: 'Lost',
        issue_number: '8',
        volume_year: null,
        publication_year: null,
        evidence: { definition_entry_id: 2 },
      },
    ],
    my_unresolved_references: [],
    ...overrides,
  }
}

function adoptResult(overrides: Partial<AdoptResult> = {}): AdoptResult {
  return {
    definition_id: 42,
    adoption_id: 12,
    custom_cbl_list_id: 77,
    already_adopted: false,
    my_unresolved_references: [],
    // The adopted participation is the caller's own Reading List exactly as the
    // adopt operation returns it: required ReadingList fields, no live entries.
    participation: {
      id: 77,
      user_id: 1,
      name: 'Omega adapted',
      mode: 'strict',
      issue_count: 2,
      created_at: '2026-12-01T00:00:00Z',
      updated_at: '2026-12-01T00:00:00Z',
      entries: [],
    },
    ...overrides,
  }
}

function relationship(
  overrides: Partial<CBLSourceReadingListRelationship> = {},
): CBLSourceReadingListRelationship {
  return {
    definition_id: 700,
    reading_list_id: 4815,
    reading_list_name: 'Saga Deluxe',
    relationship: 'exact',
    occurrence_status: 'exact',
    list_occurrence_count: 2,
    source_occurrence_count: 2,
    ordered_common_occurrence_count: 2,
    list_only_occurrence_count: 0,
    source_only_occurrence_count: 0,
    repeated_list_occurrence_count: 0,
    repeated_source_occurrence_count: 0,
    list_unresolved_occurrence_count: 0,
    source_unresolved_occurrence_count: 0,
    explicitly_linked: false,
    source_link_status: 'unlinked',
    ...overrides,
  }
}

function renderShared({
  definitions = [summary()],
  detailData = detail(),
  sources = [],
}: {
  definitions?: DefinitionSummary[]
  detailData?: SharedDefinition
  sources?: { id: number; name: string | null; source_path?: string | null }[]
} = {}) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  vi.spyOn(customCBLApi, 'definitions').mockResolvedValue({
    definitions,
    next_page_token: null,
  })
  const getDefinition = vi.spyOn(customCBLApi, 'definition').mockResolvedValue(detailData)
  const result = render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <SharedDefinitions
          discoveryQuery=""
          position="/reading-lists?view=discover"
          sources={sources}
        />
      </MemoryRouter>
    </QueryClientProvider>,
  )
  return { client, getDefinition, ...result }
}

afterEach(() => { vi.restoreAllMocks() })

describe('SharedDefinitions result actions (#7356)', () => {
  it('shows Created by you for the creator with no live personal copy and never offers Add', async () => {
    const user = userEvent.setup()
    const adopt = vi.spyOn(customCBLApi, 'adopt')
    renderShared({
      definitions: [summary({ is_authority: true })],
      detailData: detail({ is_authority: true }),
    })

    expect(await screen.findByText('Created by you')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'View details' })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Preview' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /Adopt|Remove/ })).not.toBeInTheDocument()
    expect(screen.queryByRole('link', { name: 'Open my list' })).not.toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'View details' }))
    const preview = await screen.findByRole('dialog', { name: 'Omega adapted' })
    expect(await within(preview).findByText('Created by you')).toBeInTheDocument()
    expect(
      within(preview).queryByRole('button', { name: 'Add to my reading lists' }),
    ).not.toBeInTheDocument()
    expect(adopt).not.toHaveBeenCalled()

    await user.keyboard('{Escape}')
    await waitFor(() => expect(preview).not.toBeInTheDocument())
    expect(adopt).not.toHaveBeenCalled()
  })

  it('shows Open my list for a creator original with no adoption row', async () => {
    renderShared({
      definitions: [summary({ is_authority: true, my_adoption_id: null, my_custom_cbl_list_id: 55 })],
    })

    expect(await screen.findByText('Created by you')).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'Open my list' })).toHaveAttribute(
      'href',
      '/reading-lists/55',
    )
    expect(screen.queryByRole('button', { name: 'Preview' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /Adopt|Remove/ })).not.toBeInTheDocument()
  })

  it('shows Following and Open my list for an existing follow with no removal action', async () => {
    const remove = vi.spyOn(customCBLApi, 'removeAdoption')
    renderShared({
      definitions: [summary({ my_adoption_id: 11, my_custom_cbl_list_id: 7 })],
    })

    expect(await screen.findByText('Following')).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'Open my list' })).toHaveAttribute(
      'href',
      '/reading-lists/7',
    )
    expect(screen.queryByRole('button', { name: /Remove|Adopt|Preview/ })).not.toBeInTheDocument()
    expect(remove).not.toHaveBeenCalled()
  })

  it('drops raw mode values and mapping diagnostics from result rows', async () => {
    renderShared({
      definitions: [
        summary({
          mode: 'strict',
          entry_count: 2,
          my_resolved_entry_count: 4,
          my_unresolved_reference_count: 3,
        }),
      ],
    })

    const card = await screen.findByRole('article', { name: 'Omega adapted' })
    expect(card).toHaveTextContent('Strict order · 2 issues')
    expect(card).not.toHaveTextContent(/Template default|Adopted ·|mapped|unresolved|\bstrict\b/)
  })

  it('writes only on final confirmation and shows the canonical Open my list action', async () => {
    const user = userEvent.setup()
    const adopt = vi.spyOn(customCBLApi, 'adopt').mockResolvedValue(adoptResult())
    const { client } = renderShared()
    const invalidate = vi.spyOn(client, 'invalidateQueries')

    await user.click(await screen.findByRole('button', { name: 'Preview' }))
    const preview = await screen.findByRole('dialog', { name: 'Omega adapted' })
    expect(await within(preview).findByText('Strict order · 2 issues')).toBeInTheDocument()
    expect(within(preview).getByText('1 unresolved item')).toBeInTheDocument()
    expect(
      within(preview).getByText('Issue 2: Lost #8 could not be mapped yet.'),
    ).toBeInTheDocument()
    expect(within(preview).getByText('Unresolved: Lost #8 · Checkpoint · Hold')).toBeInTheDocument()

    const add = within(preview).getByRole('button', { name: 'Add to my reading lists' })
    const order = within(preview).getByRole('region', { name: 'Shared order' })
    expect(add.compareDocumentPosition(order) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()

    await user.click(add)
    const confirm = await screen.findByRole('dialog', { name: 'Add to my reading lists?' })
    await user.click(within(confirm).getByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(confirm).not.toBeInTheDocument())
    expect(adopt).not.toHaveBeenCalled()

    await user.click(add)
    const secondConfirm = await screen.findByRole('dialog', { name: 'Add to my reading lists?' })
    await user.keyboard('{Escape}')
    await waitFor(() => expect(secondConfirm).not.toBeInTheDocument())
    expect(adopt).not.toHaveBeenCalled()

    await user.click(add)
    const finalConfirm = await screen.findByRole('dialog', {
      name: 'Add to my reading lists?',
    })
    await user.click(within(finalConfirm).getByRole('button', { name: 'Add to my reading lists' }))

    await waitFor(() => expect(adopt).toHaveBeenCalledExactlyOnceWith(42))
    expect(await within(preview).findByText('Added to Following')).toBeInTheDocument()
    expect(within(preview).getByRole('link', { name: 'Open my list' })).toHaveAttribute(
      'href',
      '/reading-lists/77',
    )
    expect(invalidate).toHaveBeenCalledWith({ queryKey: queryKeys.customCBLs.all })
  })

  it('resolves a stale preview to the existing list when another tab already added the order', async () => {
    const user = userEvent.setup()
    const adopt = vi
      .spyOn(customCBLApi, 'adopt')
      .mockResolvedValue(adoptResult({ already_adopted: true, custom_cbl_list_id: 91 }))
    renderShared()

    await user.click(await screen.findByRole('button', { name: 'Preview' }))
    const preview = await screen.findByRole('dialog', { name: 'Omega adapted' })
    await user.click(
      await within(preview).findByRole('button', { name: 'Add to my reading lists' }),
    )
    const confirm = await screen.findByRole('dialog', { name: 'Add to my reading lists?' })
    await user.click(within(confirm).getByRole('button', { name: 'Add to my reading lists' }))

    expect(await within(preview).findByText('Added to Following')).toBeInTheDocument()
    expect(within(preview).getByRole('link', { name: 'Open my list' })).toHaveAttribute(
      'href',
      '/reading-lists/91',
    )
    expect(adopt).toHaveBeenCalledExactlyOnceWith(42)
  })

  it('refreshes the relationship before presenting Add when the order was added before preview opens', async () => {
    const user = userEvent.setup()
    const adopt = vi.spyOn(customCBLApi, 'adopt')
    renderShared({
      definitions: [summary()],
      detailData: detail({ my_adoption_id: 11, my_custom_cbl_list_id: 91 }),
    })

    await user.click(await screen.findByRole('button', { name: 'Preview' }))
    const preview = await screen.findByRole('dialog', { name: 'Omega adapted' })
    expect(await within(preview).findByText('Following')).toBeInTheDocument()
    expect(within(preview).getByRole('link', { name: 'Open my list' })).toHaveAttribute(
      'href',
      '/reading-lists/91',
    )
    expect(
      within(preview).queryByRole('button', { name: 'Add to my reading lists' }),
    ).not.toBeInTheDocument()
    expect(adopt).not.toHaveBeenCalled()
  })

  it('hides Add while the preview detail is loading or failed', async () => {
    const user = userEvent.setup()
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    vi.spyOn(customCBLApi, 'definitions').mockResolvedValue({
      definitions: [summary()],
      next_page_token: null,
    })
    let fail = true
    const getDefinition = vi
      .spyOn(customCBLApi, 'definition')
      .mockImplementation(async () => {
        if (fail) throw new Error('Detail unavailable')
        return detail()
      })
    render(
      <QueryClientProvider client={client}>
        <MemoryRouter>
          <SharedDefinitions discoveryQuery="" position="/reading-lists?view=discover" />
        </MemoryRouter>
      </QueryClientProvider>,
    )

    await user.click(await screen.findByRole('button', { name: 'Preview' }))
    const preview = await screen.findByRole('dialog', { name: 'Omega adapted' })
    expect(
      within(preview).queryByRole('button', { name: 'Add to my reading lists' }),
    ).not.toBeInTheDocument()
    expect(await within(preview).findByRole('alert')).toHaveTextContent(
      'Could not load this shared order.',
    )
    expect(
      within(preview).queryByRole('button', { name: 'Add to my reading lists' }),
    ).not.toBeInTheDocument()

    fail = false
    await user.click(within(preview).getByRole('button', { name: 'Retry' }))
    expect(
      await within(preview).findByRole('button', { name: 'Add to my reading lists' }),
    ).toBeInTheDocument()
    expect(getDefinition).toHaveBeenCalledWith(42)
  })

  it('disables repeat submit while pending', async () => {
    const user = userEvent.setup()
    let resolveAdopt: (value: AdoptResult) => void = () => {}
    const pending = new Promise<AdoptResult>((resolve) => {
      resolveAdopt = resolve
    })
    const adopt = vi.spyOn(customCBLApi, 'adopt').mockReturnValue(pending)
    renderShared()

    await user.click(await screen.findByRole('button', { name: 'Preview' }))
    const preview = await screen.findByRole('dialog', { name: 'Omega adapted' })
    await user.click(
      await within(preview).findByRole('button', { name: 'Add to my reading lists' }),
    )
    const confirm = await screen.findByRole('dialog', { name: 'Add to my reading lists?' })
    const confirmButton = within(confirm).getByRole('button', { name: 'Add to my reading lists' })
    fireEvent.click(confirmButton)
    fireEvent.click(confirmButton)

    await waitFor(() => expect(adopt).toHaveBeenCalledTimes(1))
    const adding = await within(preview).findByRole('button', { name: 'Adding…' })
    expect(adding).toBeDisabled()
    expect(adding).toHaveAttribute('aria-busy', 'true')

    resolveAdopt(adoptResult())
    expect(await within(preview).findByText('Added to Following')).toBeInTheDocument()
    expect(adopt).toHaveBeenCalledTimes(1)
  })

  it('explains an ambiguous failure without blindly retrying and offers a read-only refresh', async () => {
    const user = userEvent.setup()
    const networkError = Object.assign(new Error('Network Error'), { code: 'ERR_NETWORK' })
    const adopt = vi.spyOn(customCBLApi, 'adopt').mockRejectedValue(networkError)
    const { getDefinition } = renderShared()

    await user.click(await screen.findByRole('button', { name: 'Preview' }))
    const preview = await screen.findByRole('dialog', { name: 'Omega adapted' })
    await user.click(
      await within(preview).findByRole('button', { name: 'Add to my reading lists' }),
    )
    const confirm = await screen.findByRole('dialog', { name: 'Add to my reading lists?' })
    await user.click(within(confirm).getByRole('button', { name: 'Add to my reading lists' }))

    expect(await within(preview).findByRole('alert')).toHaveTextContent(
      'Could not confirm whether this order was added.',
    )
    expect(adopt).toHaveBeenCalledTimes(2)
    const refresh = within(preview).getByRole('button', { name: 'Refresh shared lists' })
    await user.click(refresh)
    expect(adopt).toHaveBeenCalledTimes(2)
    expect(getDefinition).toHaveBeenCalledTimes(1)
  })

  it('offers the exact existing list and source comparison without mutating', async () => {
    const user = userEvent.setup()
    const adopt = vi.spyOn(customCBLApi, 'adopt')
    vi.spyOn(cblSourcesApi, 'readingListRelationships').mockResolvedValue({
      source_id: 91,
      source_revision_sha: 'rev-1',
      source_occurrence_count: 2,
      relationships: [relationship()],
    })
    renderShared({
      definitions: [summary({ source_cbl_source_list_id: 91, source_path: 'Marvel/Omega.cbl' })],
      detailData: detail({ source_cbl_source_list_id: 91, source_path: 'Marvel/Omega.cbl' }),
    })

    await user.click(await screen.findByRole('button', { name: 'Preview' }))
    const preview = await screen.findByRole('dialog', { name: 'Omega adapted' })
    const open = await within(preview).findByRole('link', { name: 'Open existing Reading List' })
    expect(open).toHaveAttribute('href', '/reading-lists/4815')
    expect(within(preview).getByRole('link', { name: 'Compare with the original source' })).toHaveAttribute(
      'href',
      '/reading-lists?view=discover&list=91',
    )
    expect(
      within(preview).queryByRole('button', { name: 'Add to my reading lists' }),
    ).not.toBeInTheDocument()
    expect(adopt).not.toHaveBeenCalled()
  })

  it('treats a follow without a live personal list id as unresolved', async () => {
    renderShared({ definitions: [summary({ my_adoption_id: 11, my_custom_cbl_list_id: null })] })
    expect(await screen.findByText('Checking your Reading Lists…')).toBeInTheDocument()
    expect(screen.queryByText('Following')).not.toBeInTheDocument()
    expect(screen.queryByRole('link', { name: 'Open my list' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Preview' })).not.toBeInTheDocument()
  })

  it('treats a non-positive source id as shared-only in the preview', async () => {
    const user = userEvent.setup()
    const relationships = vi.spyOn(cblSourcesApi, 'readingListRelationships')
    renderShared({
      definitions: [summary({ source_cbl_source_list_id: 0 })],
      detailData: detail({ source_cbl_source_list_id: 0 }),
    })
    await user.click(await screen.findByRole('button', { name: 'Preview' }))
    const preview = await screen.findByRole('dialog', { name: 'Omega adapted' })
    expect(
      await within(preview).findByRole('button', { name: 'Add to my reading lists' }),
    ).toBeInTheDocument()
    expect(relationships).not.toHaveBeenCalled()
  })

  it('hides Add while source relationship resolution fails', async () => {
    const user = userEvent.setup()
    vi.spyOn(cblSourcesApi, 'readingListRelationships').mockRejectedValue(
      new Error('Relationships unavailable'),
    )
    renderShared({
      definitions: [summary({ source_cbl_source_list_id: 91 })],
      detailData: detail({ source_cbl_source_list_id: 91 }),
    })

    await user.click(await screen.findByRole('button', { name: 'Preview' }))
    const preview = await screen.findByRole('dialog', { name: 'Omega adapted' })
    expect(await within(preview).findByRole('alert')).toHaveTextContent(
      'Could not check your Reading Lists right now.',
    )
    expect(
      within(preview).queryByRole('button', { name: 'Add to my reading lists' }),
    ).not.toBeInTheDocument()
  })
})
