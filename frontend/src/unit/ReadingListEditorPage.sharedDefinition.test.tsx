import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import ReadingListEditorPage from '../pages/ReadingListEditorPage'
import { globalCblApi } from '../services/api-global-cbl'

const invalidateAfterGlobalCblDefinitionMutation = vi.fn().mockResolvedValue(undefined)

vi.mock('../components/CustomCBLBuilder', () => ({
  default: () => <div data-testid="mock-cbl-builder" />,
}))
vi.mock('../services/api-global-cbl', () => ({
  globalCblApi: {
    list: vi.fn(),
    get: vi.fn(),
    adopt: vi.fn(),
    edit: vi.fn(),
    removeAdoption: vi.fn(),
  },
}))
vi.mock('../query/globalCblEffects', () => ({
  invalidateAfterGlobalCblDefinitionMutation: (...args: unknown[]) =>
    invalidateAfterGlobalCblDefinitionMutation(...(args as [])),
}))

const summary = {
  id: 77,
  definition_key: 'src:77',
  name: 'Shared Event Order',
  description: 'Canonical shared order',
  mode: 'strict' as const,
  authority_user_id: 999,
  is_authority: true,
  authority_custom_cbl_list_id: null,
  source_cbl_source_list_id: 10,
  source_revision_sha: 'rev-1',
  source_content_hash: 'hash-1',
  revision: 'rev-7',
  created_at: '2026-01-01T00:00:00Z',
  updated_at: '2026-01-01T00:00:00Z',
  entry_count: 2,
  adopter_count: 2,
  my_adoption_id: 42,
  my_custom_cbl_list_id: 11,
  my_resolved_entry_count: 1,
  my_unresolved_reference_count: 1,
}

const detail = {
  ...summary,
  entries: [
    { id: 1, position: 1, issue_id: 10, external_issue_identity_id: null, is_checkpoint: true, checkpoint_target_issue_ids: [], gate: 'none' as const },
    { id: 2, position: 2, issue_id: null, external_issue_identity_id: 9, is_checkpoint: false, checkpoint_target_issue_ids: [], gate: 'hold' as const },
  ],
  unresolved_references: [
    { id: 3, definition_id: 77, custom_cbl_list_id: 11, position: 2, external_issue_identity_id: 9, external_series_identity_id: null, series_name: 'Series B', issue_number: '4', volume_year: null, publication_year: null, evidence: null },
  ],
  my_unresolved_references: [
    { id: 3, definition_id: 77, custom_cbl_list_id: 11, position: 2, external_issue_identity_id: 9, external_series_identity_id: null, series_name: 'Series B', issue_number: '4', volume_year: null, publication_year: null, evidence: null },
  ],
  authored_fields: ['name', 'description', 'mode'],
  personal_fields: ['skips', 'overlap'],
}

function renderEditor(listId = 11) {
  return render(
    <MemoryRouter initialEntries={[`/reading-lists/${listId}`]}>
      <Routes>
        <Route path="/reading-lists/:id" element={<ReadingListEditorPage />} />
      </Routes>
    </MemoryRouter>,
  )
}

async function openSharedDefinitionEditor() {
  renderEditor()
  await screen.findByTestId('shared-definition-editor')
  await screen.findByTestId('shared-definition-revision')
  await waitFor(() => {
    expect(globalCblApi.get).toHaveBeenCalledWith(77)
  })
  // Wait for the full detail to render; the authored-order list needs it.
  await screen.findByTestId('shared-definition-authored-order')
}

beforeEach(() => {
  vi.clearAllMocks()
  vi.mocked(globalCblApi.list).mockResolvedValue({ definitions: [summary], next_page_token: null })
  vi.mocked(globalCblApi.get).mockResolvedValue(detail)
  vi.mocked(globalCblApi.edit).mockResolvedValue({ definition: detail, propagated_adoption_count: 2 })
})

describe('SharedDefinitionEditor', () => {
  it('renders the authored order with checkpoints, gates, and the caller mapping status', async () => {
    await openSharedDefinitionEditor()

    const order = screen.getByTestId('shared-definition-authored-order')
    expect(order).toBeInTheDocument()
    expect(order).toHaveTextContent('#1')
    expect(order).toHaveTextContent('Mapped')
    expect(order).toHaveTextContent('checkpoint')
    expect(order).toHaveTextContent('#2')
    expect(order).toHaveTextContent('Unmapped for you')
    expect(order).toHaveTextContent('hold gate')
  })

  it('surfaces a permission failure for unauthorized edits', async () => {
    vi.mocked(globalCblApi.edit).mockRejectedValue({ response: { status: 403 } })
    await openSharedDefinitionEditor()

    await userEvent.click(screen.getByTestId('shared-definition-save'))

    expect(await screen.findByTestId('shared-definition-message')).toHaveTextContent('You do not have permission to edit this shared definition.')
    expect(invalidateAfterGlobalCblDefinitionMutation).not.toHaveBeenCalled()
  })

  it('surfaces a revision conflict for stale edits', async () => {
    vi.mocked(globalCblApi.edit).mockRejectedValue({ response: { status: 409 } })
    await openSharedDefinitionEditor()

    await userEvent.click(screen.getByTestId('shared-definition-save'))

    expect(await screen.findByTestId('shared-definition-message')).toHaveTextContent('changed since you loaded it')
    expect(invalidateAfterGlobalCblDefinitionMutation).not.toHaveBeenCalled()
  })

  it('refreshes every adopter’s authored view after a successful shared edit', async () => {
    await openSharedDefinitionEditor()

    await userEvent.click(screen.getByTestId('shared-definition-save'))

    await waitFor(() => {
      expect(invalidateAfterGlobalCblDefinitionMutation).toHaveBeenCalledWith(
        expect.anything(),
        { definitionId: 77, participationListId: 11 },
      )
    })
    expect(await screen.findByTestId('shared-definition-message')).toHaveTextContent('Every adopter')
    // The shared save is recorded with the caller’s current revision (fencing).
    expect(globalCblApi.edit).toHaveBeenCalledWith(77, expect.objectContaining({ expected_revision: 'rev-7' }))
  })
})
