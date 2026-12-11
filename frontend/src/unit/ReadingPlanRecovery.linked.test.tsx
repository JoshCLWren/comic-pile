import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { ReactNode } from 'react'
import { ReadingPlanRecovery } from '../components/ReadingPlanRecovery'
import { readingPlanRecoveryApi, type PlanRecoveryPreview } from '../services/api-reading-plan-recovery'
import { issueCardsApi } from '../services/issueCardsApi'

vi.mock('../services/api-reading-plan-recovery', () => ({
  readingPlanRecoveryApi: {
    preview: vi.fn(),
    relink: vi.fn(),
  },
}))

const previewApi = vi.mocked(readingPlanRecoveryApi.preview)
const relinkApi = vi.mocked(readingPlanRecoveryApi.relink)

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
    <ReadingPlanRecovery planId={1000096} onRecovered={onRecovered} allowLinkedRelink={allowLinkedRelink} />,
    { wrapper },
  )
  return { client, onRecovered }
}

beforeEach(() => {
  vi.resetAllMocks()
  relinkApi.mockResolvedValue({ plan_id: 1000096, list_id: 1000109, status: 'relinked' })
  vi.spyOn(issueCardsApi, 'fetchCards').mockResolvedValue([])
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

  it('does not re-offer a no-op relink once the refetched preview links the chosen list', async () => {
    const user = userEvent.setup()
    const relinked: PlanRecoveryPreview = {
      ...linkedPreview,
      plan_updated_at: '2026-11-07 09:05:00+00',
      linked_list_id: 1000123,
      linked_lists: [{ list_id: 1000123, name: 'Replacement authority', list_updated_at: '2026-11-07 09:00:00+00' }],
      candidates: linkedPreview.candidates.map((candidate) => ({ ...candidate, is_linked: candidate.list_id === 1000123 })),
    }
    previewApi.mockResolvedValueOnce(linkedPreview).mockResolvedValue(relinked)
    renderRecovery(vi.fn(), true)
    await screen.findByRole('heading', { name: "Change this Plan's reading-order source" })
    await user.click(screen.getByRole('radio', { name: /Replacement authority/ }))
    await user.click(screen.getByRole('checkbox'))
    await user.click(screen.getByRole('button', { name: 'Relink to Replacement authority' }))

    await waitFor(() => expect(screen.getByTestId('current-plan-authority')).toHaveTextContent('list #1000123'))
    expect(screen.queryByRole('button', { name: /^Relink to/ })).not.toBeInTheDocument()
    expect(screen.queryByTestId('authority-change-summary')).not.toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'Return to Reading List #1000109' })).toBeInTheDocument()
    expect(relinkApi).toHaveBeenCalledOnce()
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
