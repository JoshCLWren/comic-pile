import type { ReactElement } from 'react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import { issueCardsApi } from '../services/issueCardsApi'
import { existingList } from './fixtures/customCblFixture'
import { HttpFailure, installReadingListServer, readingListServer } from './testUtils/readingListServer'
import type { ReadingListTransport } from './testUtils/readingListTransport'
const server = readingListServer()
let transport: ReadingListTransport

function makeQueryClient() {
  return new QueryClient({
    defaultOptions: {
      queries: {
        // Mirror the production client so background refetches never race the
        // imperative edits these tests make between renders.
        staleTime: 30_000,
        gcTime: 5 * 60_000,
        refetchOnWindowFocus: false,
        retry: false,
      },
      mutations: { retry: false },
    },
  })
}
function renderElement(client: QueryClient, element: ReactElement) {
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter>{element}</MemoryRouter>
    </QueryClientProvider>,
  )
}
function renderBuilder(onApplied = vi.fn()) {
  const client = makeQueryClient()
  renderElement(client, <CustomCBLBuilder planId={18} onApplied={onApplied} />)
  return { client, onApplied }
}
import {
  commitResult,
  globalSource,
  previewResponse,
  serverReplacementPreview,
} from './fixtures/customCblReplacementSources'
const undoResult = {
  target_list_id: 9,
  snapshot_id: commitResult.snapshot_id,
  updated_at: '2026-09-14T03:15:00Z',
  restored_issue_ids: [26360, 30001],
  replayed: false,
}
const staleUndoError = new HttpFailure(409, {
  detail: { code: 'replacement_undo_stale', message: 'list changed' },
})
async function openReplacementReview(
  repeatSourceEntry = false,
  renderFn: () => void = renderBuilder,
  locked = false,
) {
  server.discover.mockResolvedValue([globalSource])
  const rows = existingList.entries.map((entry) => ({
    cbl_position: entry.position,
    cbl_entry_id: entry.id,
    series_name: entry.series_name,
    issue_number: entry.issue_number,
    series_group_id: String(entry.thread_id),
    adoption_class: 'existing',
    adoption_decision: 'included_existing',
    adopted: true,
    resolved_issue_id: entry.issue_id,
    resolution_status: 'resolved_exact',
  }))
  if (repeatSourceEntry) rows.push({ ...rows[0]! })
  server.preview.mockResolvedValue(previewResponse(rows))
  renderFn()
  if (!locked) {
    fireEvent.click(screen.getByRole('button', { name: 'Create or edit custom CBL' }))
    fireEvent.change(await screen.findByLabelText('Custom CBL'), { target: { value: '9' } })
  }
  await screen.findByText('Starman #55')
  fireEvent.click(screen.getByRole('button', { name: 'Replace using CBL' }))
  fireEvent.change(screen.getByLabelText('Search global CBL sources'), { target: { value: 'Starman' } })
  fireEvent.click(screen.getByRole('button', { name: 'Find CBLs' }))
  fireEvent.click(await screen.findByRole('button', { name: /Global Starman CBL/ }))
  await screen.findByTestId('confirm-replace')
}
describe('CustomCBLBuilder replacement flows', () => {
  const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards')
  beforeEach(() => {
    vi.resetAllMocks()
    fetchCards.mockResolvedValue([])
    transport = installReadingListServer(server, { listIds: [9, 10], sourceIds: [101, globalSource.id] })
    server.replacementPreview.mockResolvedValue(serverReplacementPreview)
    server.replacementCommit.mockResolvedValue(commitResult)
    server.replacementUndo.mockResolvedValue(undoResult)
    server.list.mockResolvedValue([
      {
        id: 9,
        name: existingList.name,
        description: existingList.description,
        mode: existingList.mode,
        issue_count: 2,
        updated_at: existingList.updated_at,
      },
    ])
    server.get.mockResolvedValue(existingList)
    server.reader.mockResolvedValue({
      entries: existingList.entries.map((entry) => ({
        ...entry,
        availability: entry.status === 'read' ? 'read' : entry.skipped ? 'excluded' : 'available',
        explanation: null,
      })),
    })
    server.searchIssues.mockResolvedValue([
      {
        issue_id: 30002,
        thread_id: 9002,
        series_name: 'JSA',
        issue_number: '1',
        status: 'unread',
      },
    ])
  })
  afterEach(() => {
    const unhandled = transport.ledger.unhandled()
    transport.restore()
    expect(unhandled).toEqual([])
  })
  it('wires unresolved source material and exact issue identity into the review panel', async () => {
    server.discover.mockResolvedValue([globalSource])
    const rows = existingList.entries.map((entry) => ({
      cbl_position: entry.position,
      cbl_entry_id: entry.id,
      series_name: entry.series_name,
      issue_number: entry.issue_number,
      series_group_id: String(entry.thread_id),
      adoption_class: 'existing',
      adoption_decision: 'included_existing',
      adopted: true,
      resolved_issue_id: entry.issue_id,
      resolution_status: 'resolved_exact',
    }))
    const unresolvedRows = [2, 3].map((position) => ({
      cbl_position: position,
      cbl_entry_id: 100 + position,
      series_name: 'Starman',
      issue_number: String(55 + position),
      series_group_id: 'starman',
      adoption_class: 'unresolved',
      adoption_decision: 'unresolved',
      adopted: false,
      resolved_issue_id: null,
      resolution_status: 'unresolved',
    }))
    server.preview.mockResolvedValue(previewResponse([...rows, ...unresolvedRows]))

    renderBuilder()
    fireEvent.click(screen.getByRole('button', { name: 'Create or edit custom CBL' }))
    fireEvent.change(await screen.findByLabelText('Custom CBL'), { target: { value: '9' } })
    await screen.findByText('Starman #55')
    fireEvent.click(screen.getByRole('button', { name: 'Replace using CBL' }))
    fireEvent.change(screen.getByLabelText('Search global CBL sources'), { target: { value: 'Starman' } })
    fireEvent.click(screen.getByRole('button', { name: 'Find CBLs' }))
    fireEvent.click(await screen.findByRole('button', { name: /Global Starman CBL/ }))
    await screen.findByTestId('confirm-replace')

    expect(screen.getByTestId('cbl-replace-unresolved')).toHaveTextContent(
      '2 source entries are not in your library yet',
    )
    expect(screen.getByTestId('after-issue-number-26360')).toHaveTextContent(
      `#${existingList.entries[0]!.issue_number}`,
    )
  })

  it('replaces only the selected Reading List from a global CBL and undoes list membership only', async () => {
    const user = userEvent.setup()
    server.discover.mockResolvedValue([
      {
        id: 101,
        name: 'Global Starman CBL',
        source_path: 'starman.cbl',
        source_repository: 'shared/cbls',
        declared_issue_count: 3,
        content_hash: 'hash-101',
        revision_sha: 'revision-101',
      },
    ])
    server.preview.mockResolvedValue({
      source: {
        source_list_id: 101,
        source_repository: 'shared/cbls',
        source_path: 'starman.cbl',
        content_hash: 'hash-101',
        revision_sha: 'revision-101',
      },
      total_positions: 3,
      summary: {
        reused_existing_count: 2,
        missing_would_create_count: 1,
        excluded_count: 0,
        unresolved_count: 1,
        awaiting_opt_in_count: 0,
        final_adopted_count: 2,
        final_adopted_order: [0, 1],
        reused_existing_positions: [0, 1],
        missing_would_create_positions: [2],
        excluded_positions: [],
        unresolved_positions: [],
        awaiting_opt_in_positions: [],
      },
      entries: [
        {
          cbl_position: 0,
          cbl_entry_id: 1,
          series_name: 'Starman',
          issue_number: '55',
          series_group_id: 'starman',
          adoption_class: 'existing',
          adoption_decision: 'included_existing',
          adopted: true,
          resolved_issue_id: 26360,
          resolution_status: 'resolved_exact',
        },
        {
          cbl_position: 1,
          cbl_entry_id: 2,
          series_name: 'JSA',
          issue_number: '1',
          series_group_id: 'jsa',
          adoption_class: 'existing',
          adoption_decision: 'included_existing',
          adopted: true,
          resolved_issue_id: 30002,
          resolution_status: 'resolved_exact',
        },
        {
          cbl_position: 2,
          cbl_entry_id: 3,
          series_name: 'JSA',
          issue_number: '2',
          series_group_id: 'jsa',
          adoption_class: 'missing_importable',
          adoption_decision: 'awaiting_opt_in',
          adopted: false,
          resolved_issue_id: null,
          resolution_status: 'missing',
        },
      ],
    })
    const replacedList = {
      ...existingList,
      updated_at: '2026-09-14T03:10:00Z',
      issue_count: 3,
      entries: [
        { ...existingList.entries[0], position: 0 },
        {
          id: 94,
          position: 1,
          issue_id: 30002,
          thread_id: 9002,
          series_name: 'JSA',
          issue_number: '1',
          status: 'unread',
          is_checkpoint: false,
          gate: 'none',
          skipped: false,
        },
        { ...existingList.entries[1], position: 2 },
      ],
    }
    // Detail load, then the commit reload and the reload after Undo.
    server.get
      .mockResolvedValueOnce(existingList)
      .mockResolvedValueOnce(replacedList)
      .mockResolvedValue(existingList)
    renderBuilder()
    await user.click(screen.getByRole('button', { name: 'Create or edit custom CBL' }))
    await user.selectOptions(await screen.findByLabelText('Custom CBL'), '9')
    expect(await screen.findByText('Starman #55')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Replace using CBL' }))
    await user.type(screen.getByLabelText('Search global CBL sources'), 'Starman')
    await user.click(screen.getByRole('button', { name: 'Find CBLs' }))
    await user.click(await screen.findByRole('button', { name: /Global Starman CBL/ }))
    expect(await screen.findByTestId('cbl-replace-review')).toBeInTheDocument()
    expect(screen.getByTestId('cbl-replace-graph-impact')).toHaveTextContent('Waits-on links')
    expect(screen.getByTestId('default-30002')).toHaveTextContent('default')
    expect(screen.getByTestId('manual-30001')).toHaveTextContent('(manual)')
    expect(screen.getByText(/1 source entry is not in your library yet/)).toBeInTheDocument()
    await user.click(screen.getByTestId('confirm-replace'))
    await waitFor(() =>
      expect(server.replacementCommit).toHaveBeenCalledWith(9, {
        source_list_id: 101,
        content_hash: serverReplacementPreview.content_hash,
        revision_sha: serverReplacementPreview.revision_sha,
        expected_updated_at: serverReplacementPreview.expected_updated_at,
        issue_ids: [26360, 30002, 30001],
        entry_intents: {
          26360: { is_checkpoint: false, checkpoint_target_issue_ids: [], gate: 'none', skipped: false },
          30001: { is_checkpoint: false, checkpoint_target_issue_ids: [], gate: 'none', skipped: false },
        },
        confirm_manual_removals: false,
        idempotency_key: expect.stringMatching(/^replace-9-/),
        series_decisions: {},
        entry_decisions: { '1': true, '2': true },
      }),
    )
    expect(server.update).not.toHaveBeenCalled()
    expect(await screen.findByRole('status')).toHaveTextContent('Replaced this Reading List')
    await user.click(screen.getByRole('button', { name: 'Undo last save' }))
    await waitFor(() =>
      expect(server.replacementUndo).toHaveBeenCalledWith(9, {
        snapshot_id: commitResult.snapshot_id,
        expected_updated_at: commitResult.updated_at,
        idempotency_key: `undo-9-${commitResult.snapshot_id}-${commitResult.updated_at}`,
      }),
    )
    // The server owns list entries, order and overlap decisions; the client
    // never synthesizes a generic list update for replacement Undo.
    expect(server.update).not.toHaveBeenCalled()
    expect(await screen.findByRole('status')).toHaveTextContent('Read history and ratings were not changed')
  })
  it('reports a server stale-list rejection without writing or reloading', async () => {
    const user = userEvent.setup()
    server.discover.mockResolvedValue([
      {
        id: 101,
        name: 'Global Starman CBL',
        source_path: 'starman.cbl',
        source_repository: 'shared/cbls',
        declared_issue_count: 1,
        content_hash: 'hash-101',
        revision_sha: 'revision-101',
      },
    ])
    server.preview.mockResolvedValue({
      source: {
        source_list_id: 101,
        source_repository: 'shared/cbls',
        source_path: 'starman.cbl',
        content_hash: 'hash-101',
        revision_sha: 'revision-101',
      },
      total_positions: 1,
      summary: {
        reused_existing_count: 1,
        missing_would_create_count: 0,
        excluded_count: 0,
        unresolved_count: 0,
        awaiting_opt_in_count: 0,
        final_adopted_count: 1,
        final_adopted_order: [0],
        reused_existing_positions: [0],
        missing_would_create_positions: [],
        excluded_positions: [],
        unresolved_positions: [],
        awaiting_opt_in_positions: [],
      },
      entries: [
        {
          cbl_position: 0,
          cbl_entry_id: 1,
          series_name: 'Starman',
          issue_number: '55',
          series_group_id: 'starman',
          adoption_class: 'existing',
          adoption_decision: 'included_existing',
          adopted: true,
          resolved_issue_id: 26360,
          resolution_status: 'resolved_exact',
        },
      ],
    })
    renderBuilder()
    await user.click(screen.getByRole('button', { name: 'Create or edit custom CBL' }))
    await user.selectOptions(await screen.findByLabelText('Custom CBL'), '9')
    expect(await screen.findByText('Starman #55')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Replace using CBL' }))
    await user.type(screen.getByLabelText('Search global CBL sources'), 'Starman')
    await user.click(screen.getByRole('button', { name: 'Find CBLs' }))
    await user.click(await screen.findByRole('button', { name: /Global Starman CBL/ }))
    expect(await screen.findByTestId('cbl-replace-review')).toBeInTheDocument()
    server.replacementCommit.mockRejectedValueOnce(new HttpFailure(409, {
      detail: { code: 'reading_list_replacement_stale', message: 'stale' },
    }))
    await user.click(screen.getByTestId('confirm-replace'))
    expect(await screen.findByRole('alert')).toHaveTextContent('changed after you reviewed it')
    expect(server.update).not.toHaveBeenCalled()
    expect(server.get).toHaveBeenCalledTimes(1)
  })
  it('clears Undo after another save and rejects a stale Undo snapshot', async () => {
    const user = userEvent.setup()
    server.discover.mockResolvedValue([globalSource])
    server.preview.mockResolvedValue(
      previewResponse([
        {
          cbl_position: 0,
          cbl_entry_id: 1,
          series_name: 'Starman',
          issue_number: '55',
          series_group_id: 'starman',
          adoption_class: 'existing',
          adoption_decision: 'included_existing',
          adopted: true,
          resolved_issue_id: 26360,
          resolution_status: 'resolved_exact',
        },
      ]),
    )
    const savedAfterMove = {
      ...existingList,
      updated_at: '2026-09-14T03:20:00Z',
      entries: [
        { ...existingList.entries[1], position: 0 },
        { ...existingList.entries[0], position: 1 },
      ],
    }
    server.update.mockResolvedValueOnce(savedAfterMove).mockResolvedValue(existingList)
    server.get.mockResolvedValue(existingList)
    renderBuilder()
    await user.click(screen.getByRole('button', { name: 'Create or edit custom CBL' }))
    await user.selectOptions(await screen.findByLabelText('Custom CBL'), '9')
    expect(await screen.findByText('Starman #55')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Replace using CBL' }))
    await user.type(screen.getByLabelText('Search global CBL sources'), 'Starman')
    await user.click(screen.getByRole('button', { name: 'Find CBLs' }))
    await user.click(await screen.findByRole('button', { name: /Global Starman CBL/ }))
    await user.click(await screen.findByTestId('confirm-replace'))
    expect(await screen.findByRole('button', { name: 'Undo last save' })).toBeInTheDocument()
    // A later save supersedes the replacement snapshot; Undo now targets that
    // newer save instead of replaying the replaced membership.
    await user.click(screen.getByRole('button', { name: 'Show settings for All-Star Comics #1' }))
    await user.click(screen.getByRole('button', { name: 'Move All-Star Comics #1 earlier' }))
    await user.click(screen.getByRole('button', { name: 'Save custom CBL' }))
    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Undo last save' })).toBeInTheDocument()
    })
    await user.click(screen.getByRole('button', { name: 'Undo last save' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Undo is no longer available')
    expect(server.replacementUndo).not.toHaveBeenCalled()
    expect(server.update).toHaveBeenCalledTimes(1)
  })
  it('refuses a stale Undo snapshot without writing the old membership', async () => {
    const user = userEvent.setup()
    server.discover.mockResolvedValue([globalSource])
    server.preview.mockResolvedValue(
      previewResponse([
        {
          cbl_position: 0,
          cbl_entry_id: 1,
          series_name: 'Starman',
          issue_number: '55',
          series_group_id: 'starman',
          adoption_class: 'existing',
          adoption_decision: 'included_existing',
          adopted: true,
          resolved_issue_id: 26360,
          resolution_status: 'resolved_exact',
        },
      ]),
    )
    server.get
      .mockResolvedValueOnce(existingList)
      .mockResolvedValueOnce({ ...existingList, updated_at: commitResult.updated_at })
    server.replacementUndo.mockRejectedValueOnce(staleUndoError)
    renderBuilder()
    await user.click(screen.getByRole('button', { name: 'Create or edit custom CBL' }))
    await user.selectOptions(await screen.findByLabelText('Custom CBL'), '9')
    expect(await screen.findByText('Starman #55')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Replace using CBL' }))
    await user.type(screen.getByLabelText('Search global CBL sources'), 'Starman')
    await user.click(screen.getByRole('button', { name: 'Find CBLs' }))
    await user.click(await screen.findByRole('button', { name: /Global Starman CBL/ }))
    await user.click(await screen.findByTestId('confirm-replace'))
    await user.click(await screen.findByRole('button', { name: 'Undo last save' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Undo is no longer available')
    expect(server.replacementUndo).toHaveBeenCalledWith(9, expect.objectContaining({
      snapshot_id: commitResult.snapshot_id,
      expected_updated_at: commitResult.updated_at,
    }))
    expect(server.replacementUndo).toHaveBeenCalledTimes(1)
    expect(server.update).not.toHaveBeenCalled()
    await waitFor(() => {
      expect(screen.queryByRole('button', { name: 'Undo last save' })).not.toBeInTheDocument()
    })
  })
  it('restores checkpoint membership from the server snapshot without a client write', async () => {
    const user = userEvent.setup()
    const checkpointList = {
      ...existingList,
      entries: [
        {
          ...existingList.entries[0],
          is_checkpoint: true,
          checkpoint_target_issue_ids: [30001],
        },
        existingList.entries[1],
      ],
    }
    server.discover.mockResolvedValue([globalSource])
    server.preview.mockResolvedValue(
      previewResponse([
        {
          cbl_position: 0,
          cbl_entry_id: 1,
          series_name: 'Starman',
          issue_number: '55',
          series_group_id: 'starman',
          adoption_class: 'existing',
          adoption_decision: 'included_existing',
          adopted: true,
          resolved_issue_id: 26360,
          resolution_status: 'resolved_exact',
        },
      ]),
    )
    const replacedList = {
      ...checkpointList,
      updated_at: '2026-09-14T03:10:00Z',
      issue_count: 1,
      entries: [{ ...checkpointList.entries[0], position: 0 }],
    }
    server.get
      .mockResolvedValueOnce(checkpointList)
      .mockResolvedValueOnce(replacedList)
      .mockResolvedValue(checkpointList)
    renderBuilder()
    await user.click(screen.getByRole('button', { name: 'Create or edit custom CBL' }))
    await user.selectOptions(await screen.findByLabelText('Custom CBL'), '9')
    expect(await screen.findByText('Starman #55')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Replace using CBL' }))
    await user.type(screen.getByLabelText('Search global CBL sources'), 'Starman')
    await user.click(screen.getByRole('button', { name: 'Find CBLs' }))
    await user.click(await screen.findByRole('button', { name: /Global Starman CBL/ }))
    await user.click(await screen.findByTestId('confirm-replace'))
    await user.click(await screen.findByRole('button', { name: 'Undo last save' }))
    await waitFor(() =>
      expect(server.replacementUndo).toHaveBeenCalledWith(9, expect.objectContaining({
        snapshot_id: commitResult.snapshot_id,
        expected_updated_at: commitResult.updated_at,
      })),
    )
    expect(server.update).not.toHaveBeenCalled()
    expect(await screen.findByRole('status')).toHaveTextContent('Restored the previous list membership')
  })
  it('leaves collection-excluded source rows unchecked unless they were already saved', async () => {
    const user = userEvent.setup()
    server.discover.mockResolvedValue([globalSource])
    server.preview.mockResolvedValue(
      previewResponse([
        {
          cbl_position: 0,
          cbl_entry_id: 1,
          series_name: 'Starman',
          issue_number: '55',
          series_group_id: 'starman',
          adoption_class: 'existing',
          adoption_decision: 'included_existing',
          adopted: true,
          resolved_issue_id: 26360,
          resolution_status: 'resolved_exact',
        },
        {
          cbl_position: 1,
          cbl_entry_id: 2,
          series_name: 'All-Star Comics',
          issue_number: '1',
          series_group_id: 'all-star',
          adoption_class: 'existing',
          adoption_decision: 'excluded',
          adopted: false,
          resolved_issue_id: 30001,
          resolution_status: 'resolved_exact',
          collection_excluded: true,
        },
        {
          cbl_position: 2,
          cbl_entry_id: 3,
          series_name: 'JSA',
          issue_number: '1',
          series_group_id: 'jsa',
          adoption_class: 'existing',
          adoption_decision: 'excluded',
          adopted: false,
          resolved_issue_id: 30002,
          resolution_status: 'resolved_exact',
          collection_excluded: true,
        },
      ]),
    )
    renderBuilder()
    await user.click(screen.getByRole('button', { name: 'Create or edit custom CBL' }))
    await user.selectOptions(await screen.findByLabelText('Custom CBL'), '9')
    expect(await screen.findByText('Starman #55')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Replace using CBL' }))
    await user.type(screen.getByLabelText('Search global CBL sources'), 'Starman')
    await user.click(screen.getByRole('button', { name: 'Find CBLs' }))
    await user.click(await screen.findByRole('button', { name: /Global Starman CBL/ }))
    // An excluded row that was already saved stays visible as a saved selection;
    // a never-saved excluded row does not become a checked default.
    expect(await screen.findByTestId('toggle-30001')).toBeChecked()
    expect(screen.getByTestId('saved-30001')).toBeInTheDocument()
    expect(screen.queryByTestId('default-30001')).not.toBeInTheDocument()
    expect(screen.queryByTestId('after-30002')).not.toBeInTheDocument()
  })
  it('shows a source search failure with a retry action instead of an empty result', async () => {
    const user = userEvent.setup()
    server.discover
      .mockRejectedValueOnce(new Error('Source registry unavailable'))
      .mockResolvedValueOnce([globalSource])
    renderBuilder()
    await user.click(screen.getByRole('button', { name: 'Create or edit custom CBL' }))
    await user.selectOptions(await screen.findByLabelText('Custom CBL'), '9')
    await user.click(screen.getByRole('button', { name: 'Replace using CBL' }))
    await user.type(screen.getByLabelText('Search global CBL sources'), 'Starman')
    await user.click(screen.getByRole('button', { name: 'Find CBLs' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Source registry unavailable')
    await user.click(screen.getByRole('button', { name: 'Retry source search' }))
    expect(await screen.findByRole('button', { name: /Global Starman CBL/ })).toBeInTheDocument()
  })
  it('shows a preview failure with a retry action instead of a silent source', async () => {
    const user = userEvent.setup()
    server.discover.mockResolvedValue([globalSource])
    server.preview
      .mockRejectedValueOnce(new Error('Preview unavailable'))
      .mockResolvedValueOnce(
        previewResponse([
          {
            cbl_position: 0,
            cbl_entry_id: 1,
            series_name: 'Starman',
            issue_number: '55',
            series_group_id: 'starman',
            adoption_class: 'existing',
            adoption_decision: 'included_existing',
            adopted: true,
            resolved_issue_id: 26360,
            resolution_status: 'resolved_exact',
          },
        ]),
      )
    renderBuilder()
    await user.click(screen.getByRole('button', { name: 'Create or edit custom CBL' }))
    await user.selectOptions(await screen.findByLabelText('Custom CBL'), '9')
    expect(await screen.findByText('Starman #55')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Replace using CBL' }))
    await user.type(screen.getByLabelText('Search global CBL sources'), 'Starman')
    await user.click(screen.getByRole('button', { name: 'Find CBLs' }))
    await user.click(await screen.findByRole('button', { name: /Global Starman CBL/ }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Preview unavailable')
    await user.click(screen.getByRole('button', { name: 'Retry preview' }))
    expect(await screen.findByTestId('cbl-replace-review')).toBeInTheDocument()
  })
  it('shows export failures and revokes a created object URL', async () => {
    server.exportXml.mockResolvedValue('<ReadingList />')
    const anchorClick = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {
      throw new Error('Download blocked')
    })
    Object.defineProperty(URL, 'createObjectURL', {
      configurable: true,
      value: vi.fn(() => 'blob:failed-custom-cbl'),
    })
    Object.defineProperty(URL, 'revokeObjectURL', {
      configurable: true,
      value: vi.fn(),
    })
    renderBuilder()
    fireEvent.click(screen.getByRole('button', { name: 'Create or edit custom CBL' }))
    fireEvent.change(await screen.findByLabelText('Custom CBL'), { target: { value: '9' } })
    expect(await screen.findByText('Starman #55')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Export .cbl' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Download blocked')
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:failed-custom-cbl')
    expect(document.querySelector('a[download]')).not.toBeInTheDocument()
    anchorClick.mockRestore()
  })
  it('restores the snapshot through the server without a client wait-confirmation write', async () => {
    const replaced = { ...existingList, updated_at: commitResult.updated_at }
    server.get.mockResolvedValueOnce(existingList).mockResolvedValue(replaced)
    await openReplacementReview()
    fireEvent.click(screen.getByTestId('confirm-replace'))
    await screen.findByText(/Replaced this Reading List/)
    fireEvent.click(screen.getByRole('button', { name: 'Undo last save' }))
    await screen.findByText(/Restored the previous list membership/)
    expect(server.replacementUndo).toHaveBeenCalledWith(9, expect.objectContaining({
      snapshot_id: commitResult.snapshot_id,
      expected_updated_at: commitResult.updated_at,
    }))
    expect(server.update).not.toHaveBeenCalled()
    expect(screen.queryByRole('dialog', { name: 'Confirm undo waiting changes' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Undo last save' })).not.toBeInTheDocument()
  })
  it('clears the snapshot when the server reports no reversible replacement', async () => {
    const replaced = { ...existingList, updated_at: commitResult.updated_at }
    server.get.mockResolvedValueOnce(existingList).mockResolvedValue(replaced)
    server.replacementUndo.mockRejectedValueOnce(new HttpFailure(404, {
      detail: 'No reversible replacement snapshot for Reading List 9',
    }))
    await openReplacementReview()
    fireEvent.click(screen.getByTestId('confirm-replace'))
    await screen.findByText(/Replaced this Reading List/)
    fireEvent.click(screen.getByRole('button', { name: 'Undo last save' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Undo is no longer available')
    expect(server.update).not.toHaveBeenCalled()
    await waitFor(() => {
      expect(screen.queryByRole('button', { name: 'Undo last save' })).not.toBeInTheDocument()
    })
  })
  it('retains Undo after a transient failure and replays the same idempotency key', async () => {
    const replaced = { ...existingList, updated_at: commitResult.updated_at }
    server.replacementUndo.mockRejectedValueOnce(new Error('Connection lost'))
      .mockResolvedValueOnce(undoResult)
    server.get.mockResolvedValueOnce(existingList).mockResolvedValue(replaced)
    await openReplacementReview()
    fireEvent.click(screen.getByTestId('confirm-replace'))
    await screen.findByText(/Replaced this Reading List/)
    fireEvent.click(screen.getByRole('button', { name: 'Undo last save' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Connection lost')
    fireEvent.click(screen.getByRole('button', { name: 'Undo last save' }))
    await screen.findByText(/Restored the previous list membership/)
    expect(server.replacementUndo).toHaveBeenCalledTimes(2)
    expect(server.replacementUndo.mock.calls[0]?.[1]).toEqual(server.replacementUndo.mock.calls[1]?.[1])
    expect(server.update).not.toHaveBeenCalled()
  })
  it('shows a replacement write failure and lets the reader dismiss the review', async () => {
    server.replacementCommit.mockRejectedValueOnce(new Error('Replacement unavailable'))
    await openReplacementReview()
    fireEvent.click(screen.getByTestId('confirm-replace'))
    expect(await screen.findByRole('alert')).toHaveTextContent('Replacement unavailable')
    fireEvent.click(screen.getByTestId('cancel-replace'))
    expect(screen.queryByTestId('cbl-replace-review')).not.toBeInTheDocument()
    expect(server.replacementCommit).toHaveBeenCalledTimes(1)
    expect(server.update).not.toHaveBeenCalled()
  })
  it('deduplicates repeated source occurrences and can reload the selected source', async () => {
    await openReplacementReview(true)
    fireEvent.click(screen.getByRole('button', { name: /Global Starman CBL/ }))
    await waitFor(() => expect(server.preview).toHaveBeenCalledTimes(2))
    await waitFor(() => expect(server.replacementPreview).toHaveBeenCalledTimes(2))
    fireEvent.click(screen.getByTestId('confirm-replace'))
    await screen.findByText(/Replaced this Reading List/)
    expect(server.replacementCommit).toHaveBeenCalledWith(9, expect.objectContaining({ issue_ids: [26360, 30001] }))
  })
  it('reports an unstructured creation failure and keeps the draft name for retry', async () => {
    // A transport failure that carries no explanation at all.
    server.create.mockRejectedValue(new Error())
    renderBuilder()
    fireEvent.click(screen.getByRole('button', { name: 'Create or edit custom CBL' }))
    fireEvent.change(screen.getByLabelText('New custom CBL name'), { target: { value: 'Retry me' } })
    fireEvent.click(screen.getByRole('button', { name: 'Create' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Custom CBL operation failed.')
    expect(screen.getByLabelText('New custom CBL name')).toHaveValue('Retry me')
  })
  it('keeps a list editable after apply and delete requests fail', async () => {
    server.apply.mockRejectedValue(new Error('Apply unavailable'))
    server.delete.mockRejectedValue(new Error('Delete unavailable'))
    renderBuilder()
    fireEvent.click(screen.getByRole('button', { name: 'Create or edit custom CBL' }))
    fireEvent.change(await screen.findByLabelText('Custom CBL'), { target: { value: '9' } })
    await screen.findByText('Starman #55')
    fireEvent.click(screen.getByRole('button', { name: 'Apply to this Reading Plan' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Apply unavailable')
    // The delete failure keeps the in-page confirmation open with the error
    // visible, so the list stays editable and retryable without a reload.
    fireEvent.click(screen.getByRole('button', { name: 'Delete' }))
    const dialog = screen.getByRole('dialog', { name: 'Delete custom CBL' })
    fireEvent.click(within(dialog).getByRole('button', { name: 'Delete custom CBL' }))
    expect(await within(dialog).findByRole('alert')).toHaveTextContent('Delete unavailable')
    expect(screen.getByLabelText('Custom CBL')).toHaveValue('9')
    expect(screen.getByRole('list', { name: 'Custom CBL ordered issues' })).toHaveTextContent('Starman #55')
  })
  it('accepts older lists without optional mode, description, or gate fields', async () => {
    server.get.mockResolvedValue({ ...existingList, mode: undefined, description: null, entries: existingList.entries.map(
      (entry) => ({ ...entry, gate: undefined }),
    ) })
    await openReplacementReview()
    fireEvent.click(screen.getByTestId('confirm-replace'))
    await screen.findByText(/Replaced this Reading List/)
    expect(server.replacementCommit).toHaveBeenCalledWith(9, expect.objectContaining({
      entry_intents: {
        26360: { is_checkpoint: false, checkpoint_target_issue_ids: [], gate: 'none', skipped: false },
        30001: { is_checkpoint: false, checkpoint_target_issue_ids: [], gate: 'none', skipped: false },
      },
    }))
  })
  it('navigates to the exact list and keeps its Undo token across a remount', async () => {
    const client = makeQueryClient()
    const onListSelected = vi.fn()
    const replaced = { ...existingList, updated_at: commitResult.updated_at }
    server.get.mockResolvedValueOnce(existingList).mockResolvedValue(replaced)
    const first = renderElement(client, <CustomCBLBuilder initialListId={9} lockListSelection onListSelected={onListSelected} />)
    await openReplacementReview(false, () => {}, true)
    fireEvent.click(screen.getByTestId('confirm-replace'))
    await screen.findByText(/Replaced this Reading List/)
    expect(onListSelected).toHaveBeenCalledWith(9)
    // A fresh editor instance for the same ID stands in for the route remount.
    first.unmount()
    renderElement(client, <CustomCBLBuilder initialListId={9} lockListSelection />)
    expect(await screen.findByRole('button', { name: 'Undo last save' })).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Undo last save' }))
    await waitFor(() =>
      expect(server.replacementUndo).toHaveBeenCalledWith(9, expect.objectContaining({
        snapshot_id: commitResult.snapshot_id,
        expected_updated_at: commitResult.updated_at,
      })),
    )
    expect(server.update).not.toHaveBeenCalled()
  })
  it('never offers a replacement Undo token on a different list with the same name', async () => {
    const client = makeQueryClient()
    const replaced = { ...existingList, updated_at: commitResult.updated_at }
    server.get.mockResolvedValueOnce(existingList).mockResolvedValue(replaced)
    const view = renderElement(client, <CustomCBLBuilder planId={18} />)
    await openReplacementReview(false, () => {})
    fireEvent.click(screen.getByTestId('confirm-replace'))
    await screen.findByText(/Replaced this Reading List/)
    server.get.mockResolvedValue({ ...existingList, id: 10 })
    view.rerender(
      <QueryClientProvider client={client}>
        <MemoryRouter><CustomCBLBuilder key={10} initialListId={10} lockListSelection /></MemoryRouter>
      </QueryClientProvider>,
    )
    await screen.findByText('Starman #55')
    expect(screen.queryByRole('button', { name: 'Undo last save' })).not.toBeInTheDocument()
    expect(server.replacementUndo).not.toHaveBeenCalled()
  })
})
