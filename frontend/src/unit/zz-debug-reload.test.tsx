import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import CblDefinitionEditor from '../components/CblDefinitionEditor'
import { AxiosError, AxiosHeaders } from 'axios'

const mocks = vi.hoisted(() => ({ detail: vi.fn(), edit: vi.fn() }))
vi.mock('../services/api-global-cbl-definitions', () => ({
  globalCblDefinitionsApi: {
    list: vi.fn(), detail: mocks.detail, edit: mocks.edit, adopt: vi.fn(),
    removeAdoption: vi.fn(), applyToPlan: vi.fn(), reconciliation: vi.fn(),
  },
}))

function apiFailure(status: number, detail: unknown) {
  return new AxiosError(
    `Request failed with status code ${status}`,
    'ERR_BAD_RESPONSE',
    undefined,
    {},
    { status, statusText: '', headers: new AxiosHeaders(), config: {} as never, data: { detail } },
  )
}
function detailEntry() {
  return { id: 101, position: 0, issue_id: 11, external_issue_identity_id: null, gate: 'none', is_checkpoint: false, checkpoint_target_issue_ids: [] }
}
function authorityDetail(overrides: { revision?: string; name?: string } = {}) {
  return {
    id: 3, definition_key: 'shared-definition-3', name: overrides.name ?? 'Shared Authority Order',
    description: 'x', mode: 'strict', authority_user_id: 1, is_authority: true,
    revision: overrides.revision ?? 'rev-111111111111', created_at: 'a', updated_at: 'b',
    entry_count: 1, adopter_count: 2, my_resolved_entry_count: 1, my_unresolved_reference_count: 0,
    entries: [detailEntry()], unresolved_references: [], my_unresolved_references: [],
    authored_fields: [], personal_fields: [],
  }
}
function renderEditor() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return render(<QueryClientProvider client={client}><CblDefinitionEditor definitionId={3} /></QueryClientProvider>)
}

describe('debug reload', () => {
  beforeEach(() => { vi.resetAllMocks() })
  it('reloads', async () => {
    const user = userEvent.setup()
    mocks.detail.mockResolvedValueOnce(authorityDetail())
    mocks.detail.mockResolvedValue(authorityDetail({ revision: 'rev-222222222222', name: 'Renamed shared order' }))
    mocks.edit.mockRejectedValue(apiFailure(409, {
      code: 'global_cbl_definition_revision_conflict',
      message: 'The definition changed since it was read; reload it before editing',
      definition_id: 3, current_revision: 'rev-222222222222',
    }))
    renderEditor()
    await screen.findByTestId('shared-definition-editor')
    await user.clear(screen.getByLabelText('Shared definition name'))
    await user.type(screen.getByLabelText('Shared definition name'), 'Stale edit')
    await user.click(screen.getByRole('button', { name: 'Save shared definition' }))
    expect(await screen.findByTestId('shared-definition-edit-error')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Reload latest definition' }))
    await waitFor(() => { expect(mocks.detail).toHaveBeenCalledTimes(2) }, { timeout: 2000 })
    console.log('detail calls:', mocks.detail.mock.calls.length)
    await new Promise((r) => setTimeout(r, 300))
    console.log('fence:', screen.getByText(/Saving is fenced/).textContent)
    console.log('name value:', (screen.getByLabelText('Shared definition name') as HTMLInputElement).value)
  })
})
