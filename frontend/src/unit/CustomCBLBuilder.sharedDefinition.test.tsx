import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import { issueCardsApi } from '../services/issueCardsApi'
import type { GlobalCblDefinitionDetail } from '../services/api-global-cbl-definitions'
import { existingList } from './fixtures/customCblFixture'

const mocks = vi.hoisted(() => ({
  list: vi.fn(),
  get: vi.fn(),
  update: vi.fn(),
}))
vi.mock('../services/api-custom-cbl', async () => {
  const actual = await vi.importActual<typeof import('../services/api-custom-cbl')>(
    '../services/api-custom-cbl',
  )
  return { ...actual, customCBLApi: mocks }
})
const globalDefMocks = vi.hoisted(() => ({
  list: vi.fn(),
  get: vi.fn(),
  edit: vi.fn(),
}))
vi.mock('../services/api-global-cbl-definitions', () => ({
  globalCblDefinitionsApi: globalDefMocks,
}))

/** The shared definition linked to the open list (list 9), in authored detail form. */
function sharedDefinition(overrides: Partial<GlobalCblDefinitionDetail> = {}): GlobalCblDefinitionDetail {
  return {
    id: 77,
    definition_key: 'def-1',
    name: existingList.name,
    description: existingList.description,
    mode: existingList.mode,
    authority_user_id: 1,
    is_authority: true,
    authority_custom_cbl_list_id: null,
    source_cbl_source_list_id: null,
    source_revision_sha: null,
    source_content_hash: null,
    revision: existingList.updated_at,
    created_at: existingList.created_at,
    updated_at: existingList.updated_at,
    entry_count: existingList.entries.length,
    adopter_count: 2,
    my_adoption_id: 55,
    my_custom_cbl_list_id: existingList.id,
    my_resolved_entry_count: existingList.entries.length,
    my_unresolved_reference_count: 0,
    entries: existingList.entries.map((entry, index) => ({
      id: 500 + index,
      position: entry.position,
      issue_id: entry.issue_id,
      external_issue_identity_id: null,
      is_checkpoint: Boolean(entry.is_checkpoint),
      checkpoint_target_issue_ids: [],
      gate: entry.gate,
    })),
    unresolved_references: [],
    my_unresolved_references: [],
    authored_fields: ['name', 'description', 'mode', 'entries.position'],
    personal_fields: ['entries.skipped', 'overlap_decisions', 'read_state'],
    ...overrides,
  }
}

/** Render the editor already open on the owned list the definition is linked to. */
function renderBuilder() {
  const client = new QueryClient({
    defaultOptions: {
      queries: { staleTime: 30_000, gcTime: 5 * 60_000, refetchOnWindowFocus: false, retry: false },
      mutations: { retry: false },
    },
  })
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter><CustomCBLBuilder planId={18} initialListId={existingList.id} /></MemoryRouter>
    </QueryClientProvider>,
  )
  return client
}

beforeEach(() => {
  vi.resetAllMocks()
  mocks.list.mockResolvedValue([
    {
      id: existingList.id,
      name: existingList.name,
      description: existingList.description,
      mode: existingList.mode,
      issue_count: existingList.entries.length,
      updated_at: existingList.updated_at,
    },
  ])
  mocks.get.mockResolvedValue(existingList)
  mocks.update.mockResolvedValue(existingList)
  globalDefMocks.list.mockResolvedValue({ definitions: [], next_page_token: null })
  globalDefMocks.get.mockResolvedValue(sharedDefinition())
  globalDefMocks.edit.mockResolvedValue({ definition: sharedDefinition(), propagated_adoption_count: 3 })
})

describe('CustomCBLBuilder shared definitions (#6291)', () => {
  it('saves an authored edit through the shared definition with revision fencing', async () => {
    globalDefMocks.list.mockResolvedValue({
      definitions: [{ ...sharedDefinition(), entries: undefined } as unknown as GlobalCblDefinitionDetail],
      next_page_token: null,
    })
    globalDefMocks.list.mockResolvedValue({
      definitions: [
        {
          id: 77,
          definition_key: 'def-1',
          name: existingList.name,
          description: existingList.description,
          mode: existingList.mode,
          authority_user_id: 1,
          is_authority: true,
          authority_custom_cbl_list_id: null,
          source_cbl_source_list_id: null,
          source_revision_sha: null,
          source_content_hash: null,
          revision: existingList.updated_at,
          created_at: existingList.created_at,
          updated_at: existingList.updated_at,
          entry_count: existingList.entries.length,
          adopter_count: 2,
          my_adoption_id: 55,
          my_custom_cbl_list_id: existingList.id,
          my_resolved_entry_count: existingList.entries.length,
          my_unresolved_reference_count: 0,
        },
      ],
      next_page_token: null,
    })
    renderBuilder()
    // The editor links the open list to its shared definition.
    expect(await screen.findByTestId('shared-definition-banner')).toBeInTheDocument()
    expect(await screen.findByText('All-Star Comics #1')).toBeInTheDocument()

    fireEvent.change(screen.getByRole('textbox', { name: 'Name', exact: true }), {
      target: { value: 'Starman revised order' },
    })
    fireEvent.click(await screen.findByRole('button', { name: 'Save shared definition' }))
    await waitFor(() => expect(globalDefMocks.edit).toHaveBeenCalledTimes(1))
    const [definitionId, payload] = globalDefMocks.edit.mock.calls[0]
    expect(definitionId).toBe(77)
    // Revision fencing: the write echoes the revision the editor loaded.
    expect(payload.expected_revision).toBe(existingList.updated_at)
    expect(payload.name).toBe('Starman revised order')
    expect(payload.mode).toBe('loose')
    expect(payload.entries).toEqual([
      { issue_id: 26360, is_checkpoint: false, checkpoint_target_issue_ids: [], gate: 'none' },
      { issue_id: 30001, is_checkpoint: false, checkpoint_target_issue_ids: [], gate: 'none' },
    ])
    // Authored fields only: a reader's personal skip flags never leave the browser.
    expect(JSON.stringify(payload)).not.toContain('skipped')
    expect(await screen.findByText(/Shared definition saved\. Updated 3 adopter lists\./)).toBeInTheDocument()
    expect(screen.getByText(/Personal skips, overlap choices, and reading history were not changed\./)).toBeInTheDocument()
    // The personal save path was not used for the shared edit.
    expect(mocks.update).not.toHaveBeenCalled()
  })

  it('surfaces a permission failure when the server refuses the shared edit', async () => {
    globalDefMocks.list.mockResolvedValue({
      definitions: [
        {
          id: 77,
          definition_key: 'def-1',
          name: existingList.name,
          description: existingList.description,
          mode: existingList.mode,
          authority_user_id: 1,
          is_authority: true,
          authority_custom_cbl_list_id: null,
          source_cbl_source_list_id: null,
          source_revision_sha: null,
          source_content_hash: null,
          revision: existingList.updated_at,
          created_at: existingList.created_at,
          updated_at: existingList.updated_at,
          entry_count: existingList.entries.length,
          adopter_count: 2,
          my_adoption_id: 55,
          my_custom_cbl_list_id: existingList.id,
          my_resolved_entry_count: existingList.entries.length,
          my_unresolved_reference_count: 0,
        },
      ],
      next_page_token: null,
    })
    globalDefMocks.edit.mockRejectedValue({
      isAxiosError: true,
      response: {
        status: 403,
        data: { detail: 'Only the definition authority may edit this definition' },
      },
    })
    renderBuilder()
    expect(await screen.findByTestId('shared-definition-banner')).toBeInTheDocument()

    fireEvent.change(screen.getByRole('textbox', { name: 'Name', exact: true }), {
      target: { value: 'Starman revised order' },
    })
    fireEvent.click(await screen.findByRole('button', { name: 'Save shared definition' }))
    expect(
      await screen.findByText('You do not have permission to edit this shared CBL definition.'),
    ).toBeInTheDocument()
    expect(mocks.update).not.toHaveBeenCalled()
  })

  it('surfaces a revision conflict when the shared definition changed underneath the edit', async () => {
    globalDefMocks.list.mockResolvedValue({
      definitions: [
        {
          id: 77,
          definition_key: 'def-1',
          name: existingList.name,
          description: existingList.description,
          mode: existingList.mode,
          authority_user_id: 1,
          is_authority: true,
          authority_custom_cbl_list_id: null,
          source_cbl_source_list_id: null,
          source_revision_sha: null,
          source_content_hash: null,
          revision: existingList.updated_at,
          created_at: existingList.created_at,
          updated_at: existingList.updated_at,
          entry_count: existingList.entries.length,
          adopter_count: 2,
          my_adoption_id: 55,
          my_custom_cbl_list_id: existingList.id,
          my_resolved_entry_count: existingList.entries.length,
          my_unresolved_reference_count: 0,
        },
      ],
      next_page_token: null,
    })
    globalDefMocks.edit.mockRejectedValue({
      isAxiosError: true,
      response: {
        status: 409,
        data: {
          detail: {
            code: 'global_cbl_definition_revision_conflict',
            message: 'The definition changed since it was read; reload it before editing',
          },
        },
      },
    })
    renderBuilder()
    expect(await screen.findByTestId('shared-definition-banner')).toBeInTheDocument()

    fireEvent.change(screen.getByRole('textbox', { name: 'Name', exact: true }), {
      target: { value: 'Starman revised order' },
    })
    fireEvent.click(await screen.findByRole('button', { name: 'Save shared definition' }))
    expect(
      await screen.findByText(
        'This shared definition changed since you loaded it. Reload the latest revision, then reapply your edit.',
      ),
    ).toBeInTheDocument()
  })

  it('keeps a personal-only skip change on the personal save path', async () => {
    const user = userEvent.setup()
    globalDefMocks.list.mockResolvedValue({
      definitions: [
        {
          id: 77,
          definition_key: 'def-1',
          name: existingList.name,
          description: existingList.description,
          mode: existingList.mode,
          authority_user_id: 1,
          is_authority: true,
          authority_custom_cbl_list_id: null,
          source_cbl_source_list_id: null,
          source_revision_sha: null,
          source_content_hash: null,
          revision: existingList.updated_at,
          created_at: existingList.created_at,
          updated_at: existingList.updated_at,
          entry_count: existingList.entries.length,
          adopter_count: 2,
          my_adoption_id: 55,
          my_custom_cbl_list_id: existingList.id,
          my_resolved_entry_count: existingList.entries.length,
          my_unresolved_reference_count: 0,
        },
      ],
      next_page_token: null,
    })
    renderBuilder()
    expect(await screen.findByTestId('shared-definition-banner')).toBeInTheDocument()
    expect(await screen.findByText('All-Star Comics #1')).toBeInTheDocument()

    await user.click(screen.getByLabelText('Skip Starman #55 in this list'))
    expect(await screen.findByText('Skipped in this list')).toBeInTheDocument()
    // A personal change keeps the personal save button and never touches the definition.
    expect(screen.getByRole('button', { name: 'Save custom CBL' })).toBeEnabled()
    expect(screen.queryByRole('button', { name: 'Save shared definition' })).not.toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Save custom CBL' }))
    await waitFor(() => expect(mocks.update).toHaveBeenCalledTimes(1))
    expect(mocks.update.mock.calls[0][1].entry_intents).toEqual({
      26360: { gate: 'none', skipped: true },
      30001: { gate: 'none', skipped: false },
    })
    expect(globalDefMocks.edit).not.toHaveBeenCalled()
  })
})