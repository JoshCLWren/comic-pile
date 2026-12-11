import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { AxiosError, AxiosHeaders } from 'axios'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import CblDefinitionEditor from '../components/CblDefinitionEditor'
import {
  decodeGlobalCblDefinitionError,
  describeGlobalCblDefinitionEditError,
} from '../utils/readingListAuthoring'

const mocks = vi.hoisted(() => ({
  detail: vi.fn(),
  edit: vi.fn(),
}))

vi.mock('../services/api-global-cbl-definitions', () => ({
  globalCblDefinitionsApi: {
    list: vi.fn(),
    detail: mocks.detail,
    edit: mocks.edit,
    adopt: vi.fn(),
    removeAdoption: vi.fn(),
    applyToPlan: vi.fn(),
    reconciliation: vi.fn(),
  },
}))

/**
 * Build the failure a rejected shared-definition edit throws (#6288/#6291).
 *
 * A real `AxiosError` so `decodeGlobalCblDefinitionError` takes its AxiosError
 * branch and reads `response.data.detail`, exactly like the transport's
 * rejection. The detail payloads mirror the v2 edit endpoint: a plain string
 * for the authority 403 and the structured revision-conflict object for the
 * stale-fence 409.
 */
function apiFailure(status: number, detail: unknown): AxiosError<{ detail: unknown }> {
  const error = new AxiosError(
    `Request failed with status code ${status}`,
    status === 403 ? 'ERR_BAD_REQUEST' : 'ERR_BAD_RESPONSE',
    undefined,
    {},
    {
      status,
      statusText: '',
      headers: new AxiosHeaders(),
      config: {} as never,
      data: { detail },
    },
  )
  return error
}

/** One authored entry as served by the detail read (#6291). */
function detailEntry(
  overrides: Partial<{ id: number; issue_id: number | null; gate: string; is_checkpoint: boolean }> = {},
) {
  return {
    id: overrides.id ?? 101,
    position: 0,
    issue_id: overrides.issue_id ?? 11,
    external_issue_identity_id: null,
    gate: overrides.gate ?? 'none',
    is_checkpoint: overrides.is_checkpoint ?? false,
    checkpoint_target_issue_ids: [],
  }
}

/** The trusted authority's view of one shared definition. */
function authorityDetail(
  overrides: { revision?: string; name?: string; entries?: unknown[] } = {},
) {
  return {
    id: 3,
    definition_key: 'shared-definition-3',
    name: overrides.name ?? 'Shared Authority Order',
    description: 'Authored by the shared definition authority.',
    mode: 'strict',
    authority_user_id: 1,
    is_authority: true,
    revision: overrides.revision ?? 'rev-111111111111',
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-02T00:00:00Z',
    entry_count: 1,
    adopter_count: 2,
    my_resolved_entry_count: 1,
    my_unresolved_reference_count: 0,
    entries: overrides.entries ?? [detailEntry()],
    unresolved_references: [],
    my_unresolved_references: [],
    authored_fields: ['name', 'description', 'mode', 'entries'],
    personal_fields: ['skips', 'overlap_choices', 'reading_history'],
  }
}

/** The same definition as seen by a reader who is not the authority. */
function nonAuthorityDetail() {
  return { ...authorityDetail(), is_authority: false }
}

/** The edit result shape propagated to every adopter (#6288). */
function editResult(revision: string) {
  return {
    definition: authorityDetail({ revision, name: 'Renamed shared order' }),
    propagated_adoption_count: 2,
  }
}

function renderEditor() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  return render(
    <QueryClientProvider client={client}>
      <CblDefinitionEditor definitionId={3} />
    </QueryClientProvider>,
  )
}

/** The revision-fence sentence the editor renders, with JSX-split text joined. */
function revisionFenceText(): string {
  return screen.getByText(/Saving is fenced at revision/).textContent ?? ''
}

describe('decodeGlobalCblDefinitionError (#6288/#6291)', () => {
  it('decodes the 403 permission detail shape', () => {
    const error = apiFailure(403, {
      code: 'global_cbl_definition_forbidden',
      message: 'Only the definition authority can edit it.',
    })
    expect(decodeGlobalCblDefinitionError(error)).toEqual({
      code: 'global_cbl_definition_forbidden',
      message: 'Only the definition authority can edit it.',
      currentRevision: null,
      status: 403,
    })
  })

  it('decodes the 409 revision-conflict detail with the server revision', () => {
    const error = apiFailure(409, {
      code: 'global_cbl_definition_revision_conflict',
      message: 'The definition changed since it was read; reload it before editing',
      definition_id: 3,
      current_revision: 'rev-222222222222',
    })
    expect(decodeGlobalCblDefinitionError(error)).toEqual({
      code: 'global_cbl_definition_revision_conflict',
      message: 'The definition changed since it was read; reload it before editing',
      currentRevision: 'rev-222222222222',
      status: 409,
    })
  })

  it('treats a string detail as the message and keeps the status', () => {
    const error = apiFailure(403, 'Only the definition authority may edit this definition')
    expect(decodeGlobalCblDefinitionError(error)).toEqual({
      code: null,
      message: 'Only the definition authority may edit this definition',
      currentRevision: null,
      status: 403,
    })
  })

  it('decodes an object detail with missing fields as nulls', () => {
    const error = apiFailure(409, { code: 'global_cbl_definition_revision_conflict' })
    expect(decodeGlobalCblDefinitionError(error)).toEqual({
      code: 'global_cbl_definition_revision_conflict',
      message: null,
      currentRevision: null,
      status: 409,
    })
  })

  it('returns an empty detail with the status for an unrecognized shape', () => {
    const error = apiFailure(500, ['array detail'])
    expect(decodeGlobalCblDefinitionError(error)).toEqual({
      code: null,
      message: null,
      currentRevision: null,
      status: 500,
    })
  })

  it('returns an empty detail for a non-Error value', () => {
    expect(decodeGlobalCblDefinitionError('boom')).toEqual({
      code: null,
      message: null,
      currentRevision: null,
      status: null,
    })
  })
})

describe('describeGlobalCblDefinitionEditError (#6291)', () => {
  it('describes a 403 with the server message when the server provides one', () => {
    const error = apiFailure(403, 'Only the definition authority may edit this definition')
    expect(describeGlobalCblDefinitionEditError(error, 'fallback')).toBe(
      'Only the definition authority may edit this definition',
    )
  })

  it('describes a 403 without a usable message as the authority guidance', () => {
    const error = apiFailure(403, { code: 'global_cbl_definition_forbidden' })
    expect(describeGlobalCblDefinitionEditError(error, 'fallback')).toBe(
      'Only this shared definition\u2019s authority can edit it. Your own Reading List and progress stay personal.',
    )
  })

  it('describes a 409 revision conflict with the reload guidance', () => {
    const error = apiFailure(409, {
      code: 'global_cbl_definition_revision_conflict',
      current_revision: 'rev-2',
    })
    expect(describeGlobalCblDefinitionEditError(error, 'fallback')).toBe(
      'This shared definition changed since it was read. Reload it before editing.',
    )
  })

  it('describes the revision-conflict code even when the status is absent', () => {
    const error = apiFailure(409, {
      code: 'global_cbl_definition_revision_conflict',
      current_revision: 'rev-3',
    })
    expect(describeGlobalCblDefinitionEditError(error, 'fallback')).toBe(
      'This shared definition changed since it was read. Reload it before editing.',
    )
  })

  it('falls back to the server message and finally to the provided fallback', () => {
    const messageError = apiFailure(500, { message: 'Server said so.' })
    expect(describeGlobalCblDefinitionEditError(messageError, 'fallback')).toBe('Server said so.')
    // No detail and no Error message left: the caller's fallback wins. A bare
    // non-Error rejection is the only shape that reaches it.
    expect(describeGlobalCblDefinitionEditError({ response: { status: 500, data: {} } }, 'fallback')).toBe(
      'fallback',
    )
  })
})

describe('CblDefinitionEditor permission and revision-conflict paths (#6291)', () => {
  beforeEach(() => {
    vi.resetAllMocks()
  })

  it('blocks the editor for a reader who is not the authority', async () => {
    mocks.detail.mockResolvedValue(nonAuthorityDetail())

    renderEditor()

    expect(await screen.findByTestId('definition-not-authority')).toHaveTextContent(
      /Only this shared definition's authority can edit it/,
    )
    expect(screen.queryByTestId('shared-definition-editor')).not.toBeInTheDocument()
    expect(mocks.edit).not.toHaveBeenCalled()
  })

  it('renders the authority editor and seeds it from the shared detail', async () => {
    mocks.detail.mockResolvedValue(authorityDetail())

    renderEditor()

    expect(await screen.findByTestId('shared-definition-editor')).toBeInTheDocument()
    expect(screen.getByLabelText('Shared definition name')).toHaveValue('Shared Authority Order')
    expect(revisionFenceText()).toContain('fenced at revision rev-1111')
  })

  it('surfaces the 403 permission failure from a rejected shared edit', async () => {
    const user = userEvent.setup()
    mocks.detail.mockResolvedValue(authorityDetail())
    mocks.edit.mockRejectedValue(
      apiFailure(403, 'Only the definition authority may edit this definition'),
    )

    renderEditor()
    await screen.findByTestId('shared-definition-editor')
    await user.clear(screen.getByLabelText('Shared definition name'))
    await user.type(screen.getByLabelText('Shared definition name'), 'Usurped name')
    await user.click(screen.getByRole('button', { name: 'Save shared definition' }))

    expect(await screen.findByTestId('shared-definition-edit-error')).toHaveTextContent(
      'Only the definition authority may edit this definition',
    )
    expect(mocks.edit).toHaveBeenCalledWith(3, expect.objectContaining({ name: 'Usurped name' }))
    expect(
      screen.queryByRole('button', { name: 'Reload latest definition' }),
    ).not.toBeInTheDocument()
  })

  it('shows the revision-conflict alert and reload path, then reloads the latest revision', async () => {
    const user = userEvent.setup()
    mocks.detail.mockResolvedValueOnce(authorityDetail())
    mocks.detail.mockResolvedValue(
      authorityDetail({ revision: 'rev-222222222222', name: 'Renamed shared order' }),
    )
    mocks.edit.mockRejectedValue(
      apiFailure(409, {
        code: 'global_cbl_definition_revision_conflict',
        message: 'The definition changed since it was read; reload it before editing',
        definition_id: 3,
        current_revision: 'rev-222222222222',
      }),
    )

    renderEditor()
    await screen.findByTestId('shared-definition-editor')
    await user.clear(screen.getByLabelText('Shared definition name'))
    await user.type(screen.getByLabelText('Shared definition name'), 'Stale edit')
    await user.click(screen.getByRole('button', { name: 'Save shared definition' }))

    expect(await screen.findByTestId('shared-definition-edit-error')).toHaveTextContent(
      'The definition changed since it was read',
    )
    const reload = screen.getByRole('button', { name: 'Reload latest definition' })
    await user.click(reload)

    // The refetch clears the conflict and reseeds the draft from the server's
    // current revision and authored fields.
    await waitFor(() => {
      expect(mocks.detail).toHaveBeenCalledTimes(2)
    })
    await waitFor(() => {
      expect(revisionFenceText()).toContain('fenced at revision rev-2222')
    })
    expect(screen.queryByTestId('shared-definition-edit-error')).not.toBeInTheDocument()
    expect(
      screen.queryByRole('button', { name: 'Reload latest definition' }),
    ).not.toBeInTheDocument()
    expect(screen.getByLabelText('Shared definition name')).toHaveValue('Renamed shared order')
  })

  it('propagates a successful shared edit to every adopter without touching personal state', async () => {
    const user = userEvent.setup()
    mocks.detail.mockResolvedValue(authorityDetail())
    mocks.edit.mockResolvedValue(editResult('rev-333333333333'))

    renderEditor()
    await screen.findByTestId('shared-definition-editor')
    await user.clear(screen.getByLabelText('Shared definition name'))
    await user.type(screen.getByLabelText('Shared definition name'), 'Renamed shared order')
    await user.click(screen.getByRole('button', { name: 'Save shared definition' }))

    expect(
      await screen.findByText(/Shared definition saved and applied to 2 adoptions/),
    ).toBeInTheDocument()
    expect(mocks.edit).toHaveBeenCalledWith(
      3,
      expect.objectContaining({
        expected_revision: 'rev-111111111111',
        name: 'Renamed shared order',
      }),
    )
    await waitFor(() => {
      expect(revisionFenceText()).toContain('fenced at revision rev-3333')
    })
    // The success copy is the contract that personal skips, overlap choices
    // and reading history were not changed by the shared edit.
    expect(
      screen.getByText(/Personal skips and reading history were not changed/),
    ).toBeInTheDocument()
  })
})
