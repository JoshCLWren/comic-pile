import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { ReactElement, ReactNode } from 'react'
import AddToComicPileDialog from '../components/AddToComicPileDialog'
import { comicVineApi } from '../services/api-comicvine'
import { readingOrdersApi } from '../services/api-reading-orders'
import { createToastSpy } from './toastSpy'
import { ToastContextSpy } from './toastTestHarness'

const toast = createToastSpy()

function Wrapper({ children }: { children: ReactNode }) {
  return <ToastContextSpy value={toast}>{children}</ToastContextSpy>
}

function renderDialog(ui: ReactElement) {
  return render(ui, { wrapper: Wrapper })
}

vi.mock('../services/api-comicvine', () => ({
  comicVineApi: { importIssue: vi.fn() },
}))

vi.mock('../services/api-reading-orders', () => ({
  readingOrdersApi: {
    list: vi.fn().mockResolvedValue({ reading_orders: [] }),
  },
}))

const importIssue = vi.mocked(comicVineApi.importIssue)
const listOrders = vi.mocked(readingOrdersApi.list)

function axiosConflict(detail: unknown) {
  return Object.assign(new Error('Request failed with status code 409'), {
    isAxiosError: true,
    response: { status: 409, data: { detail } },
  })
}

function renderOpenDialog(overrides: Partial<Parameters<typeof AddToComicPileDialog>[0]> = {}) {
  const onClose = vi.fn()
  const onAdded = vi.fn()
  renderDialog(
    <AddToComicPileDialog
      isOpen
      seriesName="Astonishing X-Men"
      issueNumber="1"
      comicvineIssueId="4000-1"
      comicvineVolumeId="4050-26316"
      imageUrl={null}
      onClose={onClose}
      onAdded={onAdded}
      {...overrides}
    />,
  )
  return { onClose, onAdded }
}

beforeEach(() => {
  importIssue.mockReset()
  listOrders.mockClear()
})

describe('AddToComicPileDialog (#6336)', () => {
  it('prefills the thread title with the series name, not the issue title', async () => {
    renderOpenDialog()

    expect(await screen.findByLabelText('Thread Title')).toHaveValue('Astonishing X-Men')
    expect(screen.queryByDisplayValue('Astonishing X-Men #1')).not.toBeInTheDocument()
  })

  it('passes the volume identity through so an existing series can be joined', async () => {
    importIssue.mockResolvedValue({
      thread_id: 42,
      issue_id: 7,
      external_identity_id: 3,
      reading_order_id: null,
      position: null,
      total_items: null,
    })
    renderOpenDialog()

    fireEvent.click(screen.getByRole('button', { name: 'Add to ComicPile' }))

    await waitFor(() => expect(importIssue).toHaveBeenCalledTimes(1))
    expect(importIssue.mock.calls[0][0]).toMatchObject({
      title: 'Astonishing X-Men',
      comicvine_issue_id: 4000,
      issue_number: '1',
      comicvine_volume_id: '4050-26316',
    })
  })

  it('explains an already-owned issue instead of showing the bare axios 409', async () => {
    importIssue.mockRejectedValue(
      axiosConflict({
        code: 'duplicate_physical_issue',
        comicvine_issue_id: 4000,
        existing_issue_id: 99,
        message: 'ComicVine issue 4000 already exists as issue 99',
      }),
    )
    renderOpenDialog()

    fireEvent.click(screen.getByRole('button', { name: 'Add to ComicPile' }))

    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent(
      'This issue is already in your library as Astonishing X-Men #1.',
    )
    expect(alert).not.toHaveTextContent('Request failed with status code 409')
  })

  it('explains an occupied issue number with the existing series name', async () => {
    importIssue.mockRejectedValue(
      axiosConflict({
        code: 'issue_number_conflict',
        message: 'Issue #1 already exists in "X-Men / Dr. Doom \'98 (1998)"',
        thread_id: 12,
        thread_title: "X-Men / Dr. Doom '98 (1998)",
        issue_number: '1',
        existing_issue_id: 88,
      }),
    )
    renderOpenDialog({
      seriesName: "X-Men / Dr. Doom '98",
      issueNumber: '1',
    })

    fireEvent.click(screen.getByRole('button', { name: 'Add to ComicPile' }))

    expect(await screen.findByRole('alert')).toHaveTextContent(
      '"X-Men / Dr. Doom \'98 (1998)" already contains issue #1.',
    )
  })

  it('falls back to the server detail for other failures', async () => {
    importIssue.mockRejectedValue(
      axiosConflict({ code: 'provider_failure', message: 'ComicVine is unavailable' }),
    )
    renderOpenDialog()

    fireEvent.click(screen.getByRole('button', { name: 'Add to ComicPile' }))

    expect(await screen.findByRole('alert')).toHaveTextContent('ComicVine is unavailable')
  })
})
