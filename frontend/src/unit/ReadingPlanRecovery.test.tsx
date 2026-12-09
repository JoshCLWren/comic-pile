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

function renderRecovery(onRecovered = vi.fn()) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>
      <MemoryRouter>{children}</MemoryRouter>
    </QueryClientProvider>
  )
  render(<ReadingPlanRecovery planId={1000096} onRecovered={onRecovered} />, { wrapper })
  return { client, onRecovered }
}

beforeEach(() => {
  vi.resetAllMocks()
  previewApi.mockResolvedValue(preview)
  relinkApi.mockResolvedValue({ plan_id: 1000096, list_id: 1000109, status: 'relinked' })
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

  it('does not invent a repair for linked, ambiguous, or unavailable plans', async () => {
    previewApi.mockResolvedValueOnce({ ...preview, status: 'linked', linked_list_id: 1000109 })
    renderRecovery()
    await waitFor(() => expect(previewApi).toHaveBeenCalled())
    await waitFor(() => expect(screen.queryByRole('status')).not.toBeInTheDocument())
    expect(screen.queryByRole('heading', { name: 'Recover this Reading Plan' })).not.toBeInTheDocument()
    cleanup()

    // Each render has its own query cache and never attempts a mutation.
    previewApi.mockResolvedValueOnce({ ...preview, status: 'ambiguous' })
    renderRecovery()
    expect(await screen.findByRole('alert')).toHaveTextContent('multiple authoritative sources')
    cleanup()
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
