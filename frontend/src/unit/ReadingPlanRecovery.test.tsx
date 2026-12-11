import { cleanup, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { ReactNode } from 'react'
import { ReadingPlanRecovery } from '../components/ReadingPlanRecovery'
import { readingPlanRecoveryApi, type PlanRecoveryPreview } from '../services/api-reading-plan-recovery'
import { issueCardsApi } from '../services/issueCardsApi'
vi.spyOn(issueCardsApi, 'fetchCards').mockResolvedValue([])

vi.mock('../services/api-reading-plan-recovery', () => ({
  readingPlanRecoveryApi: {
    preview: vi.fn(),
    relink: vi.fn(),
  },
}))

const previewApi = vi.mocked(readingPlanRecoveryApi.preview)
const relinkApi = vi.mocked(readingPlanRecoveryApi.relink)

const preview: PlanRecoveryPreview = {
  plan_id: 1000096,
  plan_name: 'QA Destructive A',
  plan_updated_at: '2026-11-05 13:39:52+00',
  status: 'orphaned',
  linked_list_id: null,
  linked_lists: [],
  retained_steps: [
    { issue_id: 1121029, label: 'Superman #1' },
    { issue_id: 1121031, label: 'Superman #3' },
    { issue_id: 1121101, label: 'Batman #1' },
  ],
  candidates: [
    {
      list_id: 1000109,
      name: 'QA Destructive B - Tab2',
      mode: 'strict',
      list_updated_at: '2026-11-05 14:01:12+00',
      steps: [
        { issue_id: 1121029, label: 'Superman #1' },
        { issue_id: 1121328, label: 'Superman #2 (replacement)' },
        { issue_id: 1121101, label: 'Batman #1' },
      ],
      added_steps: [{ issue_id: 1121328, label: 'Superman #2 (replacement)' }],
      removed_steps: [{ issue_id: 1121031, label: 'Superman #3' }],
      order_changed: false,
      is_linked: false,
    },
    {
      list_id: 1000111,
      name: 'Same membership, different list identity',
      mode: 'loose',
      list_updated_at: '2026-11-06 00:00:00+00',
      steps: [
        { issue_id: 1121029, label: 'Superman #1' },
        { issue_id: 1121031, label: 'Superman #3' },
        { issue_id: 1121101, label: 'Batman #1' },
      ],
      added_steps: [],
      removed_steps: [],
      order_changed: false,
      is_linked: false,
    },
  ],
}

/**
 * Two owned lists claim authority over the same Plan, so the preview reports
 * both as linked and leaves `linked_list_id` null (#6425). A third owned list
 * is an ordinary candidate the reader may promote instead.
 */
const ambiguousPreview: PlanRecoveryPreview = {
  plan_id: 1000096,
  plan_name: 'QA Destructive A',
  plan_updated_at: '2026-11-05 13:39:52+00',
  status: 'ambiguous',
  linked_list_id: null,
  linked_lists: [
    {
      list_id: 1000109,
      name: 'QA Destructive B - Tab2',
      list_updated_at: '2026-11-05 14:01:12+00',
    },
    {
      list_id: 1000111,
      name: 'Same membership, different list identity',
      list_updated_at: '2026-11-06 00:00:00+00',
    },
  ],
  retained_steps: [
    { issue_id: 1121029, label: 'Superman #1' },
    { issue_id: 1121031, label: 'Superman #3' },
    { issue_id: 1121101, label: 'Batman #1' },
  ],
  candidates: [
    {
      list_id: 1000109,
      name: 'QA Destructive B - Tab2',
      mode: 'strict',
      list_updated_at: '2026-11-05 14:01:12+00',
      steps: [
        { issue_id: 1121029, label: 'Superman #1' },
        { issue_id: 1121328, label: 'Superman #2 (replacement)' },
        { issue_id: 1121101, label: 'Batman #1' },
      ],
      added_steps: [{ issue_id: 1121328, label: 'Superman #2 (replacement)' }],
      removed_steps: [{ issue_id: 1121031, label: 'Superman #3' }],
      order_changed: false,
      is_linked: true,
    },
    {
      list_id: 1000111,
      name: 'Same membership, different list identity',
      mode: 'loose',
      list_updated_at: '2026-11-06 00:00:00+00',
      steps: [
        { issue_id: 1121029, label: 'Superman #1' },
        { issue_id: 1121031, label: 'Superman #3' },
        { issue_id: 1121101, label: 'Batman #1' },
      ],
      added_steps: [],
      removed_steps: [],
      order_changed: false,
      is_linked: true,
    },
    {
      list_id: 1000123,
      name: 'Unlinked third list',
      mode: 'strict',
      list_updated_at: '2026-11-07 09:00:00+00',
      steps: [
        { issue_id: 1121029, label: 'Superman #1' },
        { issue_id: 1121300, label: 'Detective Comics #1' },
        { issue_id: 1121101, label: 'Batman #1' },
      ],
      added_steps: [{ issue_id: 1121300, label: 'Detective Comics #1' }],
      removed_steps: [
        { issue_id: 1121029, label: 'Superman #1' },
        { issue_id: 1121031, label: 'Superman #3' },
      ],
      order_changed: true,
      is_linked: false,
    },
  ],
}

function renderRecovery(onRecovered = vi.fn(), allowLinkedRelink = false) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>
      <MemoryRouter>{children}</MemoryRouter>
    </QueryClientProvider>
  )
  render(
    <ReadingPlanRecovery
      planId={1000096}
      onRecovered={onRecovered}
      allowLinkedRelink={allowLinkedRelink}
    />,
    { wrapper },
  )
  return { client, onRecovered }
}

beforeEach(() => {
  vi.resetAllMocks()
  previewApi.mockResolvedValue(preview)
  relinkApi.mockResolvedValue({ plan_id: 1000096, list_id: 1000109, status: 'relinked' })
  // Card metadata is batched, not per row; an empty batch keeps every surface's
  // card lookup deterministic without touching the batching assertions.
  vi.mocked(issueCardsApi.fetchCards).mockResolvedValue([])
})

describe('orphaned Reading Plan recovery', () => {
  it('shows the exact saved and replacement issue IDs and requires explicit confirmation', async () => {
    const user = userEvent.setup()
    const { onRecovered } = renderRecovery()
    await screen.findByRole('heading', { name: 'Recover this Reading Plan' })
    expect(screen.getByText(/original Reading List identity was deleted/)).toBeInTheDocument()
    expect(screen.getByText(/Creating another list with the same name does not restore its identity/)).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'open the Plan authoring UI' })).toHaveAttribute(
      'href',
      '/continuity-plans/1000096/edit?authoring=1',
    )
    expect(relinkApi).not.toHaveBeenCalled()

    await user.selectOptions(screen.getByLabelText('Reading List to relink'), '1000109')
    expect(screen.getByText('Newly authoritative issues (1):')).toBeInTheDocument()
    expect(screen.getByText('Saved Plan issues absent from this list (1):')).toBeInTheDocument()
    // The replacement appears in both the change summary and the complete proposed order.
    expect(screen.getAllByText(/issue ID 1121328/)).toHaveLength(2)
    // The omitted saved issue is still visible in the original Plan and the removal diff.
    expect(screen.getAllByText(/issue ID 1121031/)).toHaveLength(2)
    const apply = screen.getByRole('button', { name: 'Relink to QA Destructive B - Tab2' })
    expect(apply).toBeDisabled()
    await user.click(screen.getByRole('checkbox'))
    expect(apply).toBeEnabled()
    await user.click(apply)

    await waitFor(() => expect(relinkApi).toHaveBeenCalledWith(1000096, {
      list_id: 1000109,
      expected_plan_updated_at: preview.plan_updated_at,
      expected_list_updated_at: preview.candidates[0].list_updated_at,
      confirm: true,
    }))
    await waitFor(() => expect(onRecovered).toHaveBeenCalledOnce())
  })

  it('treats a same-membership list as a new explicit identity, not an automatic repair', async () => {
    const user = userEvent.setup()
    renderRecovery()
    await screen.findByRole('heading', { name: 'Recover this Reading Plan' })
    await user.selectOptions(screen.getByLabelText('Reading List to relink'), '1000111')
    expect(screen.getByText('The saved membership and order match this Reading List.')).toBeInTheDocument()
    expect(relinkApi).not.toHaveBeenCalled()

    // Changing the choice resets acknowledgement so differences are reviewed again.
    await user.click(screen.getByRole('checkbox'))
    await user.selectOptions(screen.getByLabelText('Reading List to relink'), '1000109')
    expect(screen.getByRole('button', { name: 'Relink to QA Destructive B - Tab2' })).toBeDisabled()
  })

  it('does not invent a repair for linked or unavailable plans', async () => {
    previewApi.mockResolvedValueOnce({ ...preview, status: 'linked', linked_list_id: 1000109 })
    renderRecovery()
    await waitFor(() => expect(previewApi).toHaveBeenCalled())
    await waitFor(() => expect(screen.queryByRole('status')).not.toBeInTheDocument())
    expect(screen.queryByRole('heading', { name: 'Recover this Reading Plan' })).not.toBeInTheDocument()
    expect(screen.queryByRole('heading', { name: "Choose this Plan's reading-order source" })).not.toBeInTheDocument()
    cleanup()

    // Each render has its own query cache and never attempts a mutation.
    previewApi.mockRejectedValueOnce(new Error('preview unavailable'))
    renderRecovery()
    expect(await screen.findByText('The repair preview is unavailable. No changes were made.')).toBeInTheDocument()
    expect(relinkApi).not.toHaveBeenCalled()
  })

  it('fetches card metadata only for the selected candidate and opened sections', async () => {
    const user = userEvent.setup()
    const fetchCards = vi.mocked(issueCardsApi.fetchCards)
    fetchCards.mockResolvedValue([])
    // A stable middle step that is neither retained nor in the diff: it is
    // needed only when the full proposed order is disclosed.
    previewApi.mockResolvedValue({
      ...preview,
      candidates: [
        {
          ...preview.candidates[0],
          steps: [
            ...preview.candidates[0].steps,
            { issue_id: 1121999, label: 'Batman #2 (stable middle)' },
          ],
        },
        preview.candidates[1],
      ],
    })

    renderRecovery()
    await screen.findByRole('heading', { name: 'Recover this Reading Plan' })
    expect(fetchCards).not.toHaveBeenCalled()

    const savedRefs = screen.getByText('Show saved Plan references').closest('details')
    expect(savedRefs).not.toBeNull()
    savedRefs!.open = true
    savedRefs!.dispatchEvent(new Event('toggle', { bubbles: true }))
    await waitFor(() => expect(fetchCards).toHaveBeenCalledWith([1121029, 1121031, 1121101]))

    await user.selectOptions(screen.getByLabelText('Reading List to relink'), '1000109')
    await waitFor(() =>
      expect(fetchCards).toHaveBeenCalledWith([1121029, 1121031, 1121101, 1121328]),
    )

    const fullOrder = screen.getByText('View the complete proposed reading order').closest('details')
    expect(fullOrder).not.toBeNull()
    fullOrder!.open = true
    fullOrder!.dispatchEvent(new Event('toggle', { bubbles: true }))
    await waitFor(() =>
      expect(fetchCards).toHaveBeenCalledWith([1121029, 1121031, 1121101, 1121328, 1121999]),
    )
  })

  it('shows stale-preview errors and supports reloading before retrying', async () => {
    const user = userEvent.setup()
    relinkApi.mockRejectedValueOnce(new Error('Reading List changed'))
    renderRecovery()
    await screen.findByRole('heading', { name: 'Recover this Reading Plan' })
    await user.selectOptions(screen.getByLabelText('Reading List to relink'), '1000109')
    await user.click(screen.getByRole('checkbox'))
    await user.click(screen.getByRole('button', { name: 'Relink to QA Destructive B - Tab2' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Reading List changed')
    await user.click(screen.getByRole('button', { name: 'Refresh preview' }))
    await waitFor(() => expect(previewApi.mock.calls.length).toBeGreaterThan(1))
  })
})

describe('ambiguous Reading Plan recovery', () => {
  it('renders every linked authority, the surviving references and a selectable decision', async () => {
    previewApi.mockResolvedValue(ambiguousPreview)
    renderRecovery()
    await screen.findByRole('heading', { name: "Choose this Plan's reading-order source" })
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
    expect(screen.getByText(/More than one Reading List claims authority over/)).toBeInTheDocument()
    expect(screen.getByText('QA Destructive A')).toBeInTheDocument()

    const group = screen.getByRole('group', { name: 'Authoritative Reading List' })
    expect(within(group).getByRole('radio', { name: /QA Destructive B - Tab2/ })).toBeInTheDocument()
    expect(
      within(group).getByRole('radio', { name: /Same membership, different list identity/ }),
    ).toBeInTheDocument()
    // The unlinked third list is offered, but never presented as an authority.
    expect(within(group).getByRole('radio', { name: /Unlinked third list/ })).toBeInTheDocument()
    expect(screen.getAllByText('Currently linked')).toHaveLength(2)
    expect(screen.getByText('Other owned Reading Lists (1)')).toBeInTheDocument()

    // The surviving Plan references stay visible without any disclosure.
    expect(screen.getByRole('heading', { name: 'Surviving Plan references (3)' })).toBeInTheDocument()
    expect(screen.getByText(/issue ID 1121029/)).toBeInTheDocument()
    expect(screen.getByText(/issue ID 1121031/)).toBeInTheDocument()

    // No diff, no confirmation and no mutation before a decision is made.
    expect(screen.queryByTestId('plan-recovery-diff')).not.toBeInTheDocument()
    expect(screen.queryByRole('checkbox')).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /^Relink to / })).not.toBeInTheDocument()
    expect(relinkApi).not.toHaveBeenCalled()
  })

  it('names a linked authority whose entries the preview could not read', async () => {
    previewApi.mockResolvedValue({
      ...ambiguousPreview,
      linked_lists: [
        ...ambiguousPreview.linked_lists,
        {
          list_id: 1000199,
          name: 'Deleted authoritative list',
          list_updated_at: '2026-11-07 10:00:00+00',
        },
      ],
    })
    renderRecovery()
    await screen.findByRole('heading', { name: "Choose this Plan's reading-order source" })
    expect(
      screen.getByText(/Deleted authoritative list is linked, but its current entries are unavailable/),
    ).toBeInTheDocument()
    expect(screen.queryByRole('radio', { name: /Deleted authoritative list/ })).not.toBeInTheDocument()
    expect(relinkApi).not.toHaveBeenCalled()
  })

  it('previews the membership and order diff and posts the chosen list with its optimistic tokens', async () => {
    const user = userEvent.setup()
    previewApi.mockResolvedValue(ambiguousPreview)
    const { onRecovered } = renderRecovery()
    await screen.findByRole('heading', { name: "Choose this Plan's reading-order source" })
    await user.click(screen.getByRole('radio', { name: /QA Destructive B - Tab2/ }))

    expect(screen.getByText('Newly authoritative issues (1):')).toBeInTheDocument()
    expect(screen.getByText('Saved Plan issues absent from this list (1):')).toBeInTheDocument()
    // The replacement appears in both the change summary and the complete order.
    expect(screen.getAllByText(/issue ID 1121328/)).toHaveLength(2)
    // The dropped issue stays in the surviving references and the removal diff.
    expect(screen.getAllByText(/issue ID 1121031/)).toHaveLength(2)

    // The losing authority is named before the reader commits.
    const retirement = screen.getByText(/stay as history and no longer drive this Plan/)
    expect(retirement.textContent).toContain('Same membership, different list identity')

    const apply = screen.getByRole('button', { name: 'Relink to QA Destructive B - Tab2' })
    expect(apply).toBeDisabled()
    await user.click(screen.getByRole('checkbox'))
    expect(apply).toBeEnabled()
    await user.click(apply)

    await waitFor(() => expect(relinkApi).toHaveBeenCalledWith(1000096, {
      list_id: 1000109,
      expected_plan_updated_at: ambiguousPreview.plan_updated_at,
      expected_list_updated_at: '2026-11-05 14:01:12+00',
      confirm: true,
    }))
    await waitFor(() => expect(onRecovered).toHaveBeenCalledOnce())
  })

  it('shows the reorder warning for a choice that reorders surviving issues', async () => {
    const user = userEvent.setup()
    previewApi.mockResolvedValue(ambiguousPreview)
    renderRecovery()
    await screen.findByRole('heading', { name: "Choose this Plan's reading-order source" })
    await user.click(screen.getByRole('radio', { name: /Unlinked third list/ }))
    expect(
      screen.getByText('This selection changes the relative reading order of existing issues.'),
    ).toBeInTheDocument()
    expect(relinkApi).not.toHaveBeenCalled()
  })

  it('re-requires confirmation when the reader changes the chosen authority', async () => {
    const user = userEvent.setup()
    previewApi.mockResolvedValue(ambiguousPreview)
    renderRecovery()
    await screen.findByRole('heading', { name: "Choose this Plan's reading-order source" })
    await user.click(screen.getByRole('radio', { name: /QA Destructive B - Tab2/ }))
    await user.click(screen.getByRole('checkbox'))
    expect(screen.getByRole('button', { name: 'Relink to QA Destructive B - Tab2' })).toBeEnabled()

    await user.click(screen.getByRole('radio', { name: /Unlinked third list/ }))
    expect(screen.getByRole('button', { name: 'Relink to Unlinked third list' })).toBeDisabled()
    expect(screen.getByRole('checkbox')).not.toBeChecked()
    expect(relinkApi).not.toHaveBeenCalled()
  })

  it('fetches card metadata only for the visible ambiguous sections', async () => {
    const user = userEvent.setup()
    const fetchCards = vi.mocked(issueCardsApi.fetchCards)
    fetchCards.mockResolvedValue([])
    previewApi.mockResolvedValue({
      ...ambiguousPreview,
      candidates: [
        {
          ...ambiguousPreview.candidates[0],
          steps: [
            ...ambiguousPreview.candidates[0].steps,
            { issue_id: 1121999, label: 'Batman #2 (stable middle)' },
          ],
        },
        ambiguousPreview.candidates[1],
        ambiguousPreview.candidates[2],
      ],
    })

    renderRecovery()
    await screen.findByRole('heading', { name: "Choose this Plan's reading-order source" })
    // Only the always-visible surviving references are fetched on first paint.
    await waitFor(() => expect(fetchCards).toHaveBeenCalledWith([1121029, 1121031, 1121101]))

    await user.click(screen.getByRole('radio', { name: /QA Destructive B - Tab2/ }))
    await waitFor(() =>
      expect(fetchCards).toHaveBeenCalledWith([1121029, 1121031, 1121101, 1121328]),
    )
    // Neither the unchosen linked list nor the unlinked candidate is batched.
    expect(fetchCards).not.toHaveBeenCalledWith(expect.arrayContaining([1121300]))

    const fullOrder = screen.getByText('View the complete proposed reading order').closest('details')
    expect(fullOrder).not.toBeNull()
    fullOrder!.open = true
    fullOrder!.dispatchEvent(new Event('toggle', { bubbles: true }))
    await waitFor(() =>
      expect(fetchCards).toHaveBeenCalledWith([1121029, 1121031, 1121101, 1121328, 1121999]),
    )
  })

  it('shows stale-preview errors and supports reloading before retrying', async () => {
    const user = userEvent.setup()
    previewApi.mockResolvedValue(ambiguousPreview)
    relinkApi.mockRejectedValueOnce(new Error('Plan changed; refresh'))
    renderRecovery()
    await screen.findByRole('heading', { name: "Choose this Plan's reading-order source" })
    await user.click(screen.getByRole('radio', { name: /QA Destructive B - Tab2/ }))
    await user.click(screen.getByRole('checkbox'))
    await user.click(screen.getByRole('button', { name: 'Relink to QA Destructive B - Tab2' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Plan changed; refresh')
    await user.click(screen.getByRole('button', { name: 'Refresh preview' }))
    await waitFor(() => expect(previewApi.mock.calls.length).toBeGreaterThan(1))
  })
})

/**
 * A healthy Plan with exactly one authority still needs a deliberate relink
 * surface when a Reading List's delete is blocked by that link (#6625).
 */
const linkedPreview: PlanRecoveryPreview = {
  plan_id: 1000096,
  plan_name: 'QA Destructive A',
  plan_updated_at: '2026-11-05 13:39:52+00',
  status: 'linked',
  linked_list_id: 1000109,
  linked_lists: [
    {
      list_id: 1000109,
      name: 'QA Destructive B - Tab2',
      list_updated_at: '2026-11-05 14:01:12+00',
    },
  ],
  retained_steps: [
    { issue_id: 1121029, label: 'Superman #1' },
    { issue_id: 1121031, label: 'Superman #3' },
  ],
  candidates: [
    {
      list_id: 1000109,
      name: 'QA Destructive B - Tab2',
      mode: 'strict',
      list_updated_at: '2026-11-05 14:01:12+00',
      steps: [
        { issue_id: 1121029, label: 'Superman #1' },
        { issue_id: 1121031, label: 'Superman #3' },
      ],
      added_steps: [],
      removed_steps: [],
      order_changed: false,
      is_linked: true,
    },
    {
      list_id: 1000123,
      name: 'Replacement authority',
      mode: 'loose',
      list_updated_at: '2026-11-07 09:00:00+00',
      steps: [
        { issue_id: 1121029, label: 'Superman #1' },
        { issue_id: 1121300, label: 'Detective Comics #1' },
      ],
      added_steps: [{ issue_id: 1121300, label: 'Detective Comics #1' }],
      removed_steps: [{ issue_id: 1121031, label: 'Superman #3' }],
      order_changed: false,
      is_linked: false,
    },
  ],
}

describe('linked Reading Plan authority change', () => {
  it('names the current authority by ID and relinks only after explicit confirmation', async () => {
    const user = userEvent.setup()
    previewApi.mockResolvedValue(linkedPreview)
    const { onRecovered } = renderRecovery(vi.fn(), true)

    await screen.findByRole('heading', { name: "Change this Plan's reading-order source" })
    const current = screen.getByTestId('current-plan-authority')
    expect(current).toHaveTextContent('QA Destructive B - Tab2')
    expect(current).toHaveTextContent('list #1000109')
    // The current authority is not offered as a radio: choosing it would be a no-op.
    expect(screen.queryByRole('radio', { name: /QA Destructive B - Tab2/ })).not.toBeInTheDocument()
    expect(screen.queryByRole('checkbox')).not.toBeInTheDocument()
    expect(relinkApi).not.toHaveBeenCalled()

    await user.click(screen.getByRole('radio', { name: /Replacement authority/ }))
    expect(screen.getByTestId('authority-change-summary')).toHaveTextContent(
      'Current authority: #1000109 QA Destructive B - Tab2 → New authority: #1000123 Replacement authority',
    )
    const apply = screen.getByRole('button', { name: 'Relink to Replacement authority' })
    expect(apply).toBeDisabled()
    await user.click(screen.getByRole('checkbox'))
    await user.click(apply)

    await waitFor(() => expect(relinkApi).toHaveBeenCalledWith(1000096, {
      list_id: 1000123,
      expected_plan_updated_at: linkedPreview.plan_updated_at,
      expected_list_updated_at: '2026-11-07 09:00:00+00',
      confirm: true,
    }))
    await waitFor(() => expect(onRecovered).toHaveBeenCalledOnce())
    expect(screen.getByRole('link', { name: 'Return to Reading List #1000109' })).toHaveAttribute(
      'href',
      '/reading-lists/1000109',
    )
  })

  it('keeps a linked Plan untouched unless the relink surface is explicitly enabled', async () => {
    previewApi.mockResolvedValue(linkedPreview)
    renderRecovery()
    await waitFor(() => expect(previewApi).toHaveBeenCalled())
    expect(screen.queryByRole('heading', { name: "Change this Plan's reading-order source" })).not.toBeInTheDocument()
    expect(relinkApi).not.toHaveBeenCalled()
  })

  it('writes nothing when the reader cancels or the preview is stale', async () => {
    const user = userEvent.setup()
    previewApi.mockResolvedValue(linkedPreview)
    relinkApi.mockRejectedValueOnce(new Error('List changed; refresh'))
    renderRecovery(vi.fn(), true)
    await screen.findByRole('heading', { name: "Change this Plan's reading-order source" })
    await user.click(screen.getByRole('radio', { name: /Replacement authority/ }))
    await user.click(screen.getByRole('checkbox'))
    await user.click(screen.getByRole('button', { name: 'Relink to Replacement authority' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('List changed; refresh')
    expect(screen.getByTestId('current-plan-authority')).toHaveTextContent('list #1000109')
  })
})
