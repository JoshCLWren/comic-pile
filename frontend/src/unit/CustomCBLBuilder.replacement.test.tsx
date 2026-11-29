import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import { issueCardsApi } from '../services/issueCardsApi'
import { existingList } from './fixtures/customCblFixture'
import type { ReplacementPreviewResponse } from '../services/api-custom-cbl'
import { forgetReplacementUndo } from '../utils/cblReplacementReview'

const mocks = vi.hoisted(() => ({
  list: vi.fn(),
  get: vi.fn(),
  create: vi.fn(),
  update: vi.fn(),
  delete: vi.fn(),
  searchIssues: vi.fn(),
  apply: vi.fn(),
  exportXml: vi.fn(),
  previewReplacement: vi.fn(),
  commitReplacement: vi.fn(),
  undoReplacement: vi.fn(),
}))
vi.mock('../services/api-custom-cbl', async () => {
  const actual = await vi.importActual<typeof import('../services/api-custom-cbl')>(
    '../services/api-custom-cbl',
  )
  return { ...actual, customCBLApi: mocks }
})
const cblMocks = vi.hoisted(() => ({ discover: vi.fn() }))
vi.mock('../services/api-cbl-sources', async () => {
  const actual = await vi.importActual<typeof import('../services/api-cbl-sources')>(
    '../services/api-cbl-sources',
  )
  return { ...actual, cblSourcesApi: cblMocks }
})

function renderBuilder(
  onApplied = vi.fn(),
  props: { initialListId?: number; onListSelected?: (id: number) => void } = {},
) {
  const client = new QueryClient({
    defaultOptions: {
      queries: {
        staleTime: 30_000,
        gcTime: 5 * 60_000,
        refetchOnWindowFocus: false,
        retry: false,
      },
      mutations: { retry: false },
    },
  })
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <CustomCBLBuilder
          planId={18}
          onApplied={onApplied}
          initialListId={props.initialListId}
          onListSelected={props.onListSelected}
        />
      </MemoryRouter>
    </QueryClientProvider>,
  )
  return { client, onApplied }
}

const globalSource = {
  id: 101,
  name: 'Global Starman CBL',
  source_path: 'starman.cbl',
  source_repository: 'shared/cbls',
  declared_issue_count: 2,
  content_hash: 'hash-101',
  revision_sha: 'revision-101',
}

type View = {
  issue_id: number
  position: number
  series_name: string
  issue_number: string
  gate?: string
  skipped?: boolean
  is_checkpoint?: boolean
  checkpoint_target_issue_ids?: number[]
  saved?: boolean
  manual?: boolean
}

type AdoptionRow = {
  cbl_position: number
  cbl_entry_id: number
  series_name: string
  issue_number: string
  series_group_id: string
  comicvine_issue_id: string | null
  comicvine_series_id: string | null
  resolved_issue_id: number | null
  adopted: boolean
}

const starmanRow: AdoptionRow = {
  cbl_position: 0,
  cbl_entry_id: 1,
  series_name: 'Starman',
  issue_number: '55',
  series_group_id: 'starman',
  comicvine_issue_id: '4050-1',
  comicvine_series_id: '4050',
  resolved_issue_id: 26360,
  adopted: true,
}
const jsaRow: AdoptionRow = {
  cbl_position: 1,
  cbl_entry_id: 2,
  series_name: 'JSA',
  issue_number: '1',
  series_group_id: 'jsa',
  comicvine_issue_id: '4051-1',
  comicvine_series_id: '4051',
  resolved_issue_id: 30002,
  adopted: true,
}

const beforeViews: View[] = [
  { issue_id: 26360, position: 0, series_name: 'Starman', issue_number: '55', gate: 'none', skipped: false, saved: true },
  { issue_id: 30001, position: 1, series_name: 'All-Star Comics', issue_number: '1', gate: 'none', skipped: false, saved: true, manual: true },
]

function defaultAfterViews(): View[] {
  return [
    { issue_id: 26360, position: 0, series_name: 'Starman', issue_number: '55', gate: 'none', skipped: false, saved: true },
    { issue_id: 30002, position: 1, series_name: 'JSA', issue_number: '1', gate: 'none', skipped: false, saved: true },
    { issue_id: 30001, position: 2, series_name: 'All-Star Comics', issue_number: '1', gate: 'none', skipped: false, saved: false, manual: true },
  ]
}

interface PreviewOptions {
  before?: View[]
  after?: View[]
  adoptionRows?: AdoptionRow[]
  unresolvedCount?: number
  overlapDecisions?: unknown
  expectedUpdatedAt?: string
  targetListId?: number
  targetListName?: string
  source?: typeof globalSource
}

/**
 * Decode a hand-built preview fixture at the test boundary. The generated
 * schema types its untyped JSON columns as `Record<string, never>`, so the
 * fixture is asserted once instead of chained through `unknown`.
 */
function asPreviewResponse(value: unknown): ReplacementPreviewResponse {
  // SAFETY: the fixture uses the exact native v2 preview wire fields below.
  return value as ReplacementPreviewResponse
}

function replacementPreview(options: PreviewOptions = {}): ReplacementPreviewResponse {
  const source = options.source ?? globalSource
  return asPreviewResponse({
    target_list_id: options.targetListId ?? existingList.id,
    target_list_name: options.targetListName ?? existingList.name,
    source_list_id: source.id,
    content_hash: source.content_hash,
    revision_sha: source.revision_sha,
    expected_updated_at: options.expectedUpdatedAt ?? existingList.updated_at,
    before: options.before ?? beforeViews,
    after: options.after ?? defaultAfterViews(),
    omitted_manual_issue_ids: options.after === undefined ? [30001] : [],
    unresolved_count: options.unresolvedCount ?? 0,
    adoption_entries: options.adoptionRows ?? [starmanRow, jsaRow],
    overlap_decisions: options.overlapDecisions ?? [],
  })
}

const committed = {
  target_list_id: 9,
  snapshot_id: 42,
  updated_at: '2026-09-14T03:10:00Z',
  applied_issue_ids: [26360, 30002, 30001],
  preserved_manual_issue_ids: [30001],
  replayed: false,
}
const undone = {
  target_list_id: 9,
  snapshot_id: 42,
  updated_at: '2026-09-14T03:20:00Z',
  restored_issue_ids: [26360, 30001],
  replayed: false,
}

function structuredError(code: string, message: string, status = 409) {
  return {
    isAxiosError: true,
    response: { status, data: { detail: { code, message } } },
  }
}

async function openReview(preview = replacementPreview()) {
  cblMocks.discover.mockResolvedValue([globalSource])
  mocks.previewReplacement.mockResolvedValue(preview)
  fireEvent.click(screen.getByRole('button', { name: 'Create or edit custom CBL' }))
  fireEvent.change(await screen.findByLabelText('Custom CBL'), { target: { value: '9' } })
  await screen.findByText('Starman #55')
  fireEvent.click(screen.getByRole('button', { name: 'Replace using CBL' }))
  fireEvent.change(screen.getByLabelText('Search global CBL sources'), { target: { value: 'Starman' } })
  fireEvent.click(screen.getByRole('button', { name: 'Find CBLs' }))
  fireEvent.click(await screen.findByRole('button', { name: /Global Starman CBL/ }))
  await screen.findByTestId('confirm-replace')
}

describe('CustomCBLBuilder transactional replacement', () => {
  const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards')
  beforeEach(() => {
    vi.resetAllMocks()
    // The retained snapshot is module-scoped so it survives a navigation
    // remount; each test starts from a clean review.
    forgetReplacementUndo(9)
    forgetReplacementUndo(10)
    fetchCards.mockResolvedValue([])
    mocks.list.mockResolvedValue([
      {
        id: 9,
        name: existingList.name,
        description: existingList.description,
        mode: existingList.mode,
        issue_count: 2,
        updated_at: existingList.updated_at,
      },
    ])
    mocks.get.mockResolvedValue(existingList)
    mocks.searchIssues.mockResolvedValue([])
    mocks.commitReplacement.mockResolvedValue(committed)
    mocks.undoReplacement.mockResolvedValue(undone)
  })

  it('commits through the transactional endpoint with exact source identity and undoes via the server snapshot', async () => {
    const user = userEvent.setup()
    renderBuilder()
    await openReview()

    expect(mocks.previewReplacement).toHaveBeenCalledWith(9, {
      source_list_id: globalSource.id,
      series_decisions: {},
      entry_decisions: {},
    })
    const review = screen.getByTestId('cbl-replace-review')
    expect(review).toHaveTextContent('Reading List #9')
    expect(screen.getByTestId('comicvine-26360')).toHaveTextContent('CV 4050-1')
    expect(screen.getByTestId('cbl-replace-graph-impact')).toHaveTextContent('Waits-on links')

    await user.click(screen.getByTestId('confirm-replace'))
    await waitFor(() => expect(mocks.commitReplacement).toHaveBeenCalledTimes(1))
    expect(mocks.commitReplacement).toHaveBeenCalledWith(9, expect.objectContaining({
      source_list_id: globalSource.id,
      content_hash: globalSource.content_hash,
      revision_sha: globalSource.revision_sha,
      expected_updated_at: existingList.updated_at,
      issue_ids: [26360, 30002, 30001],
      confirm_manual_removals: false,
      overlap_decisions: [],
      idempotency_key: expect.any(String),
      entry_intents: {
        26360: expect.objectContaining({ gate: 'none', skipped: false }),
        30002: expect.objectContaining({ gate: 'none', skipped: false }),
        30001: expect.objectContaining({ gate: 'none', skipped: false }),
      },
      entry_decisions: { 1: true, 2: true },
    }))
    // The commit never routes through the generic list update.
    expect(mocks.update).not.toHaveBeenCalled()
    expect(await screen.findByRole('status')).toHaveTextContent('Replaced this Reading List')

    await user.click(screen.getByTestId('undo-replacement'))
    await waitFor(() => expect(mocks.undoReplacement).toHaveBeenCalledTimes(1))
    expect(mocks.undoReplacement).toHaveBeenCalledWith(9, {
      snapshot_id: 42,
      expected_updated_at: committed.updated_at,
      idempotency_key: expect.any(String),
    })
    expect(await screen.findByRole('status')).toHaveTextContent('Read history and ratings were not changed')
    expect(screen.queryByTestId('undo-replacement')).not.toBeInTheDocument()
  })

  it('targets the exact owned list when two lists share a name', async () => {
    const onListSelected = vi.fn()
    const sibling = { ...existingList, id: 10, name: existingList.name, updated_at: '2026-09-14T03:30:00Z' }
    mocks.list.mockResolvedValue([
      { id: 9, name: sibling.name, description: null, mode: 'loose', issue_count: 2, updated_at: existingList.updated_at },
      { id: 10, name: sibling.name, description: null, mode: 'loose', issue_count: 2, updated_at: sibling.updated_at },
    ])
    mocks.get.mockImplementation(async (id: number) => (id === 10 ? sibling : existingList))
    renderBuilder(vi.fn(), { initialListId: 10, onListSelected })
    cblMocks.discover.mockResolvedValue([globalSource])
    mocks.previewReplacement.mockResolvedValue(
      replacementPreview({ targetListId: 10, expectedUpdatedAt: sibling.updated_at }),
    )
    mocks.commitReplacement.mockResolvedValue({ ...committed, target_list_id: 10 })

    await screen.findByText('Starman #55')
    fireEvent.click(screen.getByRole('button', { name: 'Replace using CBL' }))
    fireEvent.change(screen.getByLabelText('Search global CBL sources'), { target: { value: 'Starman' } })
    fireEvent.click(screen.getByRole('button', { name: 'Find CBLs' }))
    fireEvent.click(await screen.findByRole('button', { name: /Global Starman CBL/ }))
    const review = await screen.findByTestId('cbl-replace-review')
    expect(review).toHaveTextContent('Reading List #10')
    expect(mocks.previewReplacement).toHaveBeenCalledWith(10, expect.objectContaining({ source_list_id: 101 }))
    fireEvent.click(screen.getByTestId('confirm-replace'))
    await waitFor(() => expect(mocks.commitReplacement).toHaveBeenCalledWith(10, expect.anything()))
    expect(onListSelected).toHaveBeenCalledWith(10)
  })

  it('writes nothing when the server rejects a stale list review', async () => {
    const user = userEvent.setup()
    mocks.commitReplacement.mockRejectedValueOnce(
      structuredError('reading_list_replacement_stale', 'This Reading List changed since you reviewed it'),
    )
    renderBuilder()
    await openReview()
    await user.click(screen.getByTestId('confirm-replace'))
    expect(await screen.findByRole('alert')).toHaveTextContent('changed after you reviewed it')
    expect(mocks.commitReplacement).toHaveBeenCalledTimes(1)
    expect(mocks.update).not.toHaveBeenCalled()
    expect(screen.queryByTestId('undo-replacement')).not.toBeInTheDocument()
  })

  it('writes nothing when the source revision changed after the review', async () => {
    mocks.commitReplacement.mockRejectedValueOnce(
      structuredError('cbl_source_revision_stale', 'The CBL source revision changed after you reviewed it'),
    )
    renderBuilder()
    await openReview()
    fireEvent.click(screen.getByTestId('confirm-replace'))
    expect(await screen.findByRole('alert')).toHaveTextContent('chosen CBL source changed')
    expect(mocks.update).not.toHaveBeenCalled()
  })

  it('explains the manual-removal guard and the idempotency conflict without a second write', async () => {
    const user = userEvent.setup()
    mocks.commitReplacement
      .mockRejectedValueOnce(structuredError(
        'manual_entry_removal_requires_confirmation',
        'Saved manual entries require an explicit opt-out',
      ))
      .mockRejectedValueOnce(structuredError(
        'replacement_idempotency_conflict',
        'This replacement was already submitted',
      ))
    renderBuilder()
    await openReview()

    await user.click(screen.getByTestId('confirm-replace'))
    expect(await screen.findByRole('alert')).toHaveTextContent('Saved entries would be dropped')
    expect(mocks.commitReplacement).toHaveBeenCalledTimes(1)
    expect(mocks.update).not.toHaveBeenCalled()

    await user.click(screen.getByTestId('confirm-replace'))
    expect(await screen.findByRole('alert')).toHaveTextContent('already submitted')
    expect(mocks.commitReplacement).toHaveBeenCalledTimes(2)
  })

  it('reports a missing replacement target and clears a missing Undo snapshot', async () => {
    mocks.commitReplacement.mockRejectedValueOnce(
      structuredError('reading_list_replacement_not_found', 'No target list for this review'),
    )
    renderBuilder()
    await openReview()
    fireEvent.click(screen.getByTestId('confirm-replace'))
    expect(await screen.findByRole('alert')).toHaveTextContent('No reversible replacement snapshot')
    expect(mocks.update).not.toHaveBeenCalled()
  })

  it('clears the Undo affordance when the retained snapshot no longer exists', async () => {
    mocks.undoReplacement.mockRejectedValueOnce(
      structuredError('replacement_snapshot_not_found', 'Snapshot already restored'),
    )
    renderBuilder()
    await openReview()
    fireEvent.click(screen.getByTestId('confirm-replace'))
    await screen.findByText(/Replaced this Reading List/)
    fireEvent.click(screen.getByTestId('undo-replacement'))
    expect(await screen.findByRole('alert')).toHaveTextContent('No reversible replacement snapshot')
    await waitFor(() => expect(screen.queryByTestId('undo-replacement')).not.toBeInTheDocument())
  })

  it('preserves manual extras by default and requires an explicit opt-out to drop them', async () => {
    const user = userEvent.setup()
    renderBuilder()
    await openReview()
    expect(screen.getByTestId('toggle-30001')).toBeChecked()
    await user.click(screen.getByTestId('toggle-30001'))
    expect(screen.queryByTestId('confirm-replace')).toBeDisabled()
    const optOut = screen.getByTestId('confirm-manual-removals')
    expect(optOut).toHaveTextContent('Remove 1 saved entry')
    await user.click(within(optOut).getByRole('checkbox'))
    expect(screen.getByTestId('confirm-replace')).toBeEnabled()
    await user.click(screen.getByTestId('confirm-replace'))
    await waitFor(() => expect(mocks.commitReplacement).toHaveBeenCalledWith(9, expect.objectContaining({
      confirm_manual_removals: true,
      issue_ids: [26360, 30002],
    })))
  })

  it('canceling the review commits nothing', async () => {
    renderBuilder()
    await openReview()
    fireEvent.click(screen.getByTestId('cancel-replace'))
    expect(screen.queryByTestId('cbl-replace-review')).not.toBeInTheDocument()
    expect(mocks.commitReplacement).not.toHaveBeenCalled()
    expect(mocks.undoReplacement).not.toHaveBeenCalled()
  })

  it('reuses one idempotency key across retries so a retry cannot duplicate the replacement', async () => {
    mocks.commitReplacement
      .mockRejectedValueOnce(new Error('Connection lost'))
      .mockResolvedValueOnce(committed)
    renderBuilder()
    await openReview()
    fireEvent.click(screen.getByTestId('confirm-replace'))
    await screen.findByRole('alert')
    fireEvent.click(screen.getByTestId('confirm-replace'))
    await waitFor(() => expect(mocks.commitReplacement).toHaveBeenCalledTimes(2))
    const firstKey = mocks.commitReplacement.mock.calls[0][1].idempotency_key
    const secondKey = mocks.commitReplacement.mock.calls[1][1].idempotency_key
    expect(firstKey).toBeTruthy()
    expect(secondKey).toBe(firstKey)
  })

  it('clears Undo when a later list change makes the retained snapshot stale', async () => {
    mocks.undoReplacement.mockRejectedValueOnce(
      structuredError('replacement_undo_stale', 'This Reading List changed since the replacement'),
    )
    renderBuilder()
    await openReview()
    fireEvent.click(screen.getByTestId('confirm-replace'))
    await screen.findByText(/Replaced this Reading List/)
    fireEvent.click(screen.getByTestId('undo-replacement'))
    expect(await screen.findByRole('alert')).toHaveTextContent('Undo is no longer available')
    expect(mocks.undoReplacement).toHaveBeenCalledTimes(1)
    await waitFor(() => expect(screen.queryByTestId('undo-replacement')).not.toBeInTheDocument())
  })

  it('carries committed checklist choices and overlap decisions into preview and commit', async () => {
    const overlapDecisions = [
      { overlap_id: '4050:jsa', choice: 'protect_order' },
    ]
    const withChoices = {
      ...existingList,
      selections: {
        entry_decisions: { 1: true, 2: false },
        series_decisions: { starman: true },
      },
      overlap_decisions: overlapDecisions,
    }
    mocks.get.mockResolvedValue(withChoices)
    renderBuilder()
    await openReview(replacementPreview({ overlapDecisions }))

    expect(mocks.previewReplacement).toHaveBeenCalledWith(9, expect.objectContaining({
      entry_decisions: { 1: true, 2: false },
      series_decisions: { starman: true },
    }))
    fireEvent.click(screen.getByTestId('confirm-replace'))
    await waitFor(() => expect(mocks.commitReplacement).toHaveBeenCalledTimes(1))
    expect(mocks.commitReplacement).toHaveBeenCalledWith(9, expect.objectContaining({
      overlap_decisions: overlapDecisions,
      // The saved per-entry exclusion must be restored, not overwritten by
      // the panel's default-included state (#4027 A7).
      entry_decisions: expect.objectContaining({ 1: true, 2: false }),
      series_decisions: { starman: true },
    }))
  })

  it('keeps a volume choice already made in the source-linked Add/Update flow', async () => {
    // #4023 persists whole-volume exclusions as position-keyed series_overrides.
    // The replacement review must start with that volume unchecked and carry
    // the choice into the transactional commit (#4027 A7).
    mocks.get.mockResolvedValue({
      ...existingList,
      selections: { series_overrides: { 1: false } },
    })
    renderBuilder()
    await openReview()

    expect(screen.getByTestId('toggle-30002')).not.toBeChecked()
    expect(screen.getByTestId('toggle-26360')).toBeChecked()

    await userEvent.click(screen.getByTestId('confirm-replace'))
    await waitFor(() => expect(mocks.commitReplacement).toHaveBeenCalledTimes(1))
    expect(mocks.commitReplacement).toHaveBeenCalledWith(9, expect.objectContaining({
      issue_ids: [26360, 30001],
      entry_decisions: expect.objectContaining({ 2: false }),
    }))
  })

  it('shows unresolved source material clearly', async () => {
    renderBuilder()
    await openReview(replacementPreview({ unresolvedCount: 2 }))
    expect(screen.getByText(/2 source entries are not in your library yet/)).toBeInTheDocument()
  })

  it('shows a preview failure with a retry action', async () => {
    cblMocks.discover.mockResolvedValue([globalSource])
    mocks.previewReplacement
      .mockRejectedValueOnce(new Error('Preview unavailable'))
      .mockResolvedValueOnce(replacementPreview())
    renderBuilder()
    fireEvent.click(screen.getByRole('button', { name: 'Create or edit custom CBL' }))
    fireEvent.change(await screen.findByLabelText('Custom CBL'), { target: { value: '9' } })
    await screen.findByText('Starman #55')
    fireEvent.click(screen.getByRole('button', { name: 'Replace using CBL' }))
    fireEvent.change(screen.getByLabelText('Search global CBL sources'), { target: { value: 'Starman' } })
    fireEvent.click(screen.getByRole('button', { name: 'Find CBLs' }))
    fireEvent.click(await screen.findByRole('button', { name: /Global Starman CBL/ }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Preview unavailable')
    fireEvent.click(screen.getByRole('button', { name: 'Retry preview' }))
    expect(await screen.findByTestId('cbl-replace-review')).toBeInTheDocument()
  })

  it('shows a source search failure with a retry action', async () => {
    cblMocks.discover
      .mockRejectedValueOnce(new Error('Source registry unavailable'))
      .mockResolvedValueOnce([globalSource])
    renderBuilder()
    fireEvent.click(screen.getByRole('button', { name: 'Create or edit custom CBL' }))
    fireEvent.change(await screen.findByLabelText('Custom CBL'), { target: { value: '9' } })
    await screen.findByText('Starman #55')
    fireEvent.click(screen.getByRole('button', { name: 'Replace using CBL' }))
    fireEvent.change(screen.getByLabelText('Search global CBL sources'), { target: { value: 'Starman' } })
    fireEvent.click(screen.getByRole('button', { name: 'Find CBLs' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Source registry unavailable')
    fireEvent.click(screen.getByRole('button', { name: 'Retry source search' }))
    expect(await screen.findByRole('button', { name: /Global Starman CBL/ })).toBeInTheDocument()
  })

  it('reports an unstructured creation failure and keeps the draft name for retry', async () => {
    mocks.create.mockRejectedValue({ unavailable: true })
    renderBuilder()
    fireEvent.click(screen.getByRole('button', { name: 'Create or edit custom CBL' }))
    fireEvent.change(screen.getByLabelText('New custom CBL name'), { target: { value: 'Retry me' } })
    fireEvent.click(screen.getByRole('button', { name: 'Create' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Custom CBL operation failed.')
    expect(screen.getByLabelText('New custom CBL name')).toHaveValue('Retry me')
  })

  it('keeps a list editable after apply and delete requests fail', async () => {
    mocks.apply.mockRejectedValue(new Error('Apply unavailable'))
    mocks.delete.mockRejectedValue(new Error('Delete unavailable'))
    renderBuilder()
    fireEvent.click(screen.getByRole('button', { name: 'Create or edit custom CBL' }))
    fireEvent.change(await screen.findByLabelText('Custom CBL'), { target: { value: '9' } })
    await screen.findByText('Starman #55')
    fireEvent.click(screen.getByRole('button', { name: 'Apply to this Reading Plan' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Apply unavailable')
    fireEvent.click(screen.getByRole('button', { name: 'Delete' }))
    const dialog = screen.getByRole('dialog', { name: 'Delete custom CBL' })
    fireEvent.click(within(dialog).getByRole('button', { name: 'Delete custom CBL' }))
    expect(await within(dialog).findByRole('alert')).toHaveTextContent('Delete unavailable')
    expect(screen.getByLabelText('Custom CBL')).toHaveValue('9')
    expect(screen.getByRole('list', { name: 'Custom CBL ordered issues' })).toHaveTextContent('Starman #55')
  })

  it('discards old selection and consent when the same issue IDs return at a new version', async () => {
    const user = userEvent.setup()
    renderBuilder()
    await openReview()

    // Review decision #1: drop the saved manual extra and approve its removal.
    await user.click(screen.getByTestId('toggle-30001'))
    await user.click(within(screen.getByTestId('confirm-manual-removals')).getByRole('checkbox'))
    expect(screen.getByTestId('confirm-replace')).toBeEnabled()

    // A refetch returns the exact same ordered issue IDs but a new list version
    // and changed saved/manual intent. The old decision must not survive it.
    const nextVersion = '2026-11-29T00:00:00Z'
    mocks.previewReplacement.mockResolvedValue(replacementPreview({
      expectedUpdatedAt: nextVersion,
      after: [
        { issue_id: 26360, position: 0, series_name: 'Starman', issue_number: '55', gate: 'none', skipped: false, saved: true },
        { issue_id: 30002, position: 1, series_name: 'JSA', issue_number: '1', gate: 'none', skipped: false, saved: true },
        { issue_id: 30001, position: 2, series_name: 'All-Star Comics', issue_number: '1', gate: 'none', skipped: false, saved: true },
      ],
    }))
    fireEvent.click(await screen.findByRole('button', { name: /Global Starman CBL/ }))
    await waitFor(() => expect(screen.getByTestId('toggle-30001')).toBeChecked())
    expect(screen.queryByTestId('confirm-manual-removals')).not.toBeInTheDocument()

    await user.click(screen.getByTestId('confirm-replace'))
    await waitFor(() => expect(mocks.commitReplacement).toHaveBeenCalledTimes(1))
    expect(mocks.commitReplacement).toHaveBeenCalledWith(9, expect.objectContaining({
      expected_updated_at: nextVersion,
      issue_ids: [26360, 30002, 30001],
      confirm_manual_removals: false,
    }))
  })

  it('retains the Undo affordance when the refresh after commit fails', async () => {
    renderBuilder()
    await openReview()
    const readsBeforeCommit = mocks.get.mock.calls.length
    mocks.get.mockRejectedValueOnce(new Error('Refresh unavailable'))

    fireEvent.click(screen.getByTestId('confirm-replace'))
    expect(await screen.findByRole('status')).toHaveTextContent('Replaced this Reading List')
    expect(await screen.findByRole('alert')).toHaveTextContent('could not be reloaded')
    expect(mocks.commitReplacement).toHaveBeenCalledTimes(1)
    expect(mocks.get.mock.calls.length).toBeGreaterThan(readsBeforeCommit)
    expect(mocks.update).not.toHaveBeenCalled()
    expect(screen.getByTestId('undo-replacement')).toBeInTheDocument()

    await userEvent.click(screen.getByTestId('reload-list'))
    await waitFor(() => expect(screen.queryByRole('alert')).not.toBeInTheDocument())
    expect(mocks.commitReplacement).toHaveBeenCalledTimes(1)
  })

  it('reports Undo success separately when the refresh after Undo fails', async () => {
    renderBuilder()
    await openReview()
    fireEvent.click(screen.getByTestId('confirm-replace'))
    await screen.findByText(/Replaced this Reading List/)
    mocks.get.mockRejectedValueOnce(new Error('Refresh unavailable'))

    fireEvent.click(screen.getByTestId('undo-replacement'))
    expect(await screen.findByRole('status')).toHaveTextContent('Restored the previous list membership')
    expect(await screen.findByRole('alert')).toHaveTextContent('could not be reloaded')
    expect(mocks.undoReplacement).toHaveBeenCalledTimes(1)
    expect(mocks.update).not.toHaveBeenCalled()
    expect(screen.queryByTestId('undo-replacement')).not.toBeInTheDocument()

    await userEvent.click(screen.getByTestId('reload-list'))
    await waitFor(() => expect(screen.queryByRole('alert')).not.toBeInTheDocument())
    expect(mocks.undoReplacement).toHaveBeenCalledTimes(1)
  })

  it('keeps the server Undo snapshot after navigation remounts the exact list editor', async () => {
    const user = userEvent.setup()
    const onListSelected = vi.fn()
    cblMocks.discover.mockResolvedValue([globalSource])
    mocks.previewReplacement.mockResolvedValue(replacementPreview())
    // An initialListId opens the builder directly, as the owned-list editor does.
    renderBuilder(vi.fn(), { initialListId: 9, onListSelected })
    await screen.findByText('Starman #55')
    fireEvent.click(screen.getByRole('button', { name: 'Replace using CBL' }))
    fireEvent.change(screen.getByLabelText('Search global CBL sources'), { target: { value: 'Starman' } })
    fireEvent.click(screen.getByRole('button', { name: 'Find CBLs' }))
    fireEvent.click(await screen.findByRole('button', { name: /Global Starman CBL/ }))
    await screen.findByTestId('confirm-replace')
    await user.click(screen.getByTestId('confirm-replace'))
    await waitFor(() => expect(onListSelected).toHaveBeenCalledWith(9))
    // The real page navigates to /reading-lists/9, remounting the builder with
    // the same owned list; the snapshot must survive that remount.
    cleanup()
    renderBuilder(vi.fn(), { initialListId: 9 })
    await screen.findByText('Starman #55')
    expect(screen.getByTestId('undo-replacement')).toBeInTheDocument()
    await user.click(screen.getByTestId('undo-replacement'))
    await waitFor(() => expect(mocks.undoReplacement).toHaveBeenCalledTimes(1))
    expect(mocks.undoReplacement).toHaveBeenCalledWith(9, expect.objectContaining({
      snapshot_id: 42,
    }))
  })

  it('accepts older lists without optional mode, description, or gate fields', async () => {
    mocks.get.mockResolvedValue({
      ...existingList,
      mode: undefined,
      description: null,
      entries: existingList.entries.map((entry) => ({ ...entry, gate: undefined })),
    })
    renderBuilder()
    await openReview()
    await userEvent.click(screen.getByTestId('confirm-replace'))
    await waitFor(() => expect(mocks.commitReplacement).toHaveBeenCalledTimes(1))
    expect(mocks.commitReplacement).toHaveBeenCalledWith(9, expect.objectContaining({
      issue_ids: [26360, 30002, 30001],
      entry_intents: {
        26360: expect.objectContaining({ gate: 'none', skipped: false }),
        30002: expect.objectContaining({ gate: 'none', skipped: false }),
        30001: expect.objectContaining({ gate: 'none', skipped: false }),
      },
    }))
    expect(mocks.update).not.toHaveBeenCalled()
  })

  it('shows export failures and revokes a created object URL', async () => {
    mocks.exportXml.mockResolvedValue('<ReadingList />')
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
})
