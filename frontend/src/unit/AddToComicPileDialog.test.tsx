import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import type { ReactElement } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import AddToComicPileDialog from '../components/AddToComicPileDialog'

function renderDialog(ui: ReactElement) {
  return render(<MemoryRouter>{ui}</MemoryRouter>)
}

const mocks = vi.hoisted(() => ({
  importIssue: vi.fn(),
  listReadingOrders: vi.fn(),
  showToast: vi.fn(),
}))

vi.mock('../services/api-comicvine', async () => {
  const actual = await vi.importActual<typeof import('../services/api-comicvine')>(
    '../services/api-comicvine',
  )
  return {
    ...actual,
    comicVineApi: {
      ...actual.comicVineApi,
      importIssue: mocks.importIssue,
    },
  }
})

vi.mock('../services/api-reading-orders', () => ({
  readingOrdersApi: {
    list: mocks.listReadingOrders,
  },
}))

vi.mock('../contexts/useToast', () => ({
  useToast: () => ({ showToast: mocks.showToast }),
}))

describe('AddToComicPileDialog', () => {
  beforeEach(() => {
    vi.resetAllMocks()
    mocks.listReadingOrders.mockResolvedValue({ reading_orders: [] })
    mocks.importIssue.mockResolvedValue({
      thread_id: 77,
      issue_id: 88,
      external_identity_id: 99,
      reading_order_id: null,
      position: null,
      total_items: null,
    })
  })

  it('prefills Thread Title with series name and volume year only, never issue number', () => {
    renderDialog(
      <AddToComicPileDialog
        isOpen
        seriesName="Astonishing X-Men"
        volumeYear={2004}
        issueNumber="1"
        comicvineIssueId="12345"
        comicvineVolumeId="4050-123"
        imageUrl={null}
        onClose={vi.fn()}
        onAdded={vi.fn()}
      />,
    )

    // SAFETY: getByLabelText returns HTMLElement; this test asserts on the rendered input's value.
    const title = screen.getByLabelText('Thread Title') as HTMLInputElement
    expect(title.value).toBe('Astonishing X-Men (2004)')
    expect(title.value).not.toContain('#1')
  })

  it('keeps the prefilled title editable', async () => {
    const user = userEvent.setup()
    renderDialog(
      <AddToComicPileDialog
        isOpen
        seriesName="Astonishing X-Men"
        volumeYear={2004}
        issueNumber="1"
        comicvineIssueId="12345"
        imageUrl={null}
        onClose={vi.fn()}
        onAdded={vi.fn()}
      />,
    )

    // SAFETY: getByLabelText returns HTMLElement; this test asserts on the rendered input's value.
    const title = screen.getByLabelText('Thread Title') as HTMLInputElement
    await user.clear(title)
    await user.type(title, 'My Custom Title')
    expect(title.value).toBe('My Custom Title')
  })

  it('sends the normalized ComicVine volume identity when present', async () => {
    const user = userEvent.setup()
    renderDialog(
      <AddToComicPileDialog
        isOpen
        seriesName="Astonishing X-Men"
        volumeYear={2004}
        issueNumber="1"
        comicvineIssueId="12345"
        comicvineVolumeId="4050-67890"
        imageUrl={null}
        onClose={vi.fn()}
        onAdded={vi.fn()}
      />,
    )

    await user.click(screen.getByRole('button', { name: 'Add to ComicPile' }))

    await waitFor(() => expect(mocks.importIssue).toHaveBeenCalledTimes(1))
    expect(mocks.importIssue).toHaveBeenCalledWith(
      expect.objectContaining({
        title: 'Astonishing X-Men (2004)',
        comicvine_issue_id: 12345,
        issue_number: '1',
        comicvine_volume_id: 67890,
      }),
    )
  })

  it('names and links the existing thread for an already-owned 409 response', async () => {
    const user = userEvent.setup()
    const onAdded = vi.fn()
    mocks.importIssue.mockRejectedValue({
      isAxiosError: true,
      response: {
        status: 409,
        data: {
          detail: {
            code: 'duplicate_physical_issue',
            comicvine_issue_id: 66893,
            existing_thread_id: 152,
            existing_thread_title: 'CBL: Gambit (1999)',
            existing_issue_id: 42,
            existing_issue_number: '5',
            message: 'ComicVine issue 66893 already exists as issue 42',
          },
        },
      },
      message: 'Request failed with status code 409',
    })

    renderDialog(
      <AddToComicPileDialog
        isOpen
        seriesName="Gambit"
        volumeYear={1999}
        issueNumber="5"
        comicvineIssueId="66893"
        imageUrl={null}
        onClose={vi.fn()}
        onAdded={onAdded}
      />,
    )

    await user.click(screen.getByRole('button', { name: 'Add to ComicPile' }))

    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent('CBL: Gambit (1999) #5 is already in your ComicPile.')
    expect(alert).not.toHaveTextContent('Request failed with status code 409')
    expect(screen.getByRole('link', { name: 'Open CBL: Gambit (1999)' })).toHaveAttribute(
      'href',
      '/thread/152?issue=42#issue-42',
    )
    expect(onAdded).not.toHaveBeenCalled()
    expect(mocks.showToast).not.toHaveBeenCalled()
  })

  it('renders a plain occupied-issue-number conflict and names the series thread', async () => {
    const user = userEvent.setup()
    mocks.importIssue.mockRejectedValue({
      isAxiosError: true,
      response: {
        status: 409,
        data: {
          detail: {
            code: 'duplicate_issue_number',
            existing_thread_id: 152,
            existing_thread_title: 'CBL: Astonishing X-Men (1999)',
            existing_issue_id: 42,
            existing_issue_number: '1',
            message: 'Issue number 1 already exists in CBL: Astonishing X-Men (1999)',
          },
        },
      },
      message: 'Request failed with status code 409',
    })

    renderDialog(
      <AddToComicPileDialog
        isOpen
        seriesName="Astonishing X-Men"
        issueNumber="1"
        comicvineIssueId="12345"
        imageUrl={null}
        onClose={vi.fn()}
        onAdded={vi.fn()}
      />,
    )

    await user.click(screen.getByRole('button', { name: 'Add to ComicPile' }))

    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent('Issue 1 is already in CBL: Astonishing X-Men (1999). Open that series instead of adding a duplicate.')
    expect(alert).not.toHaveTextContent('Request failed with status code 409')
    expect(screen.getByRole('link', { name: 'Open CBL: Astonishing X-Men (1999)' })).toHaveAttribute(
      'href',
      '/thread/152?issue=42#issue-42',
    )
  })

  it('offers to open an existing series when the issue itself is not present yet', async () => {
    const user = userEvent.setup()
    const onAdded = vi.fn()
    mocks.importIssue.mockRejectedValue({
      isAxiosError: true,
      response: {
        status: 409,
        data: {
          detail: {
            code: 'duplicate_series',
            existing_thread_id: 152,
            existing_thread_title: 'CBL: Gambit (1999)',
            existing_issue_id: null,
            existing_issue_number: null,
            message: 'Series CBL: Gambit (1999) already exists in your ComicPile',
          },
        },
      },
      message: 'Request failed with status code 409',
    })

    renderDialog(
      <AddToComicPileDialog
        isOpen
        seriesName="Gambit"
        volumeYear={1999}
        issueNumber="6"
        comicvineIssueId="66894"
        imageUrl={null}
        onClose={vi.fn()}
        onAdded={onAdded}
      />,
    )

    await user.click(screen.getByRole('button', { name: 'Add to ComicPile' }))

    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent('CBL: Gambit (1999) is already in your ComicPile. Open that series to map this issue there instead of adding a duplicate.')
    expect(screen.getByRole('link', { name: 'Open CBL: Gambit (1999)' })).toHaveAttribute('href', '/thread/152')
    expect(onAdded).not.toHaveBeenCalled()
    expect(mocks.showToast).not.toHaveBeenCalled()
  })
})
