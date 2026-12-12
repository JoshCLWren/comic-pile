import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import AddToComicPileDialog from '../components/AddToComicPileDialog'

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
    render(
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

  it('requests the compact variant for provider art at thumbnail size (#6722)', () => {
    const { container } = render(
      <AddToComicPileDialog
        isOpen
        seriesName="Astonishing X-Men"
        issueNumber="1"
        comicvineIssueId="12345"
        imageUrl="https://comicvine.gamespot.com/a/uploads/original/11/117763/2403520-cover.jpg"
        onClose={vi.fn()}
        onAdded={vi.fn()}
      />,
    )
    expect(container.querySelector('img')?.getAttribute('src')).toBe(
      'https://comicvine.gamespot.com/a/uploads/scale_small/11/117763/2403520-cover.jpg',
    )
  })

  it('keeps the prefilled title editable', async () => {
    const user = userEvent.setup()
    render(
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
    render(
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

  it('renders a conflict sentence naming the existing thread and issue for an already-owned 409 response', async () => {
    const user = userEvent.setup()
    mocks.importIssue.mockRejectedValue({
      isAxiosError: true,
      response: {
        status: 409,
        data: {
          detail: {
            code: 'duplicate_physical_issue',
            comicvine_issue_id: 12345,
            existing_issue_id: 42,
            thread_id: 77,
            thread_title: 'CBL: Astonishing X-Men (2004)',
            message: 'ComicVine issue 12345 already exists as issue 42',
          },
        },
      },
      message: 'Request failed with status code 409',
    })

    render(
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
      { wrapper: ({ children }) => <MemoryRouter>{children}</MemoryRouter> },
    )

    await user.click(screen.getByRole('button', { name: 'Add to ComicPile' }))

    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent(
      'Astonishing X-Men #1 is already in "CBL: Astonishing X-Men (2004)" (Issue 42). Open that thread instead of adding a duplicate.',
    )
    expect(alert).not.toHaveTextContent('Request failed with status code 409')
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
            message: 'Issue number 1 already exists in this thread',
          },
        },
      },
      message: 'Request failed with status code 409',
    })

    render(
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
    expect(alert).toHaveTextContent('Issue 1 is already in Astonishing X-Men. Open that series instead of adding a duplicate.')
    expect(alert).not.toHaveTextContent('Request failed with status code 409')
  })

  it('renders an Open link to the existing thread for an occupied issue number 409', async () => {
    const user = userEvent.setup()
    const onClose = vi.fn()
    mocks.importIssue.mockRejectedValue({
      isAxiosError: true,
      response: {
        status: 409,
        data: {
          detail: {
            code: 'issue_number_conflict',
            thread_id: 152,
            thread_title: 'CBL: Gambit (1999)',
            issue_number: '5',
            existing_issue_id: 404,
            message: 'Issue number 5 already exists in thread 152',
          },
        },
      },
      message: 'Request failed with status code 409',
    })

    render(
      <AddToComicPileDialog
        isOpen
        seriesName="Gambit"
        issueNumber="5"
        comicvineIssueId="66893"
        imageUrl={null}
        onClose={onClose}
        onAdded={vi.fn()}
      />,
      { wrapper: ({ children }) => <MemoryRouter>{children}</MemoryRouter> },
    )

    await user.click(screen.getByRole('button', { name: 'Add to ComicPile' }))

    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent(
      'Issue 5 is already in "CBL: Gambit (1999)". Open that series instead of adding a duplicate.',
    )

    const link = screen.getByRole('link', { name: /CBL: Gambit \(1999\)/ })
    expect(link).toHaveAttribute('href', '/thread/152?issue=404#issue-404')
    await user.click(link)
    expect(onClose).toHaveBeenCalled()
  })
})
