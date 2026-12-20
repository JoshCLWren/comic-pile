import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { SharedDefinitions } from '../components/readingLists/SharedDefinitions'
import { customCBLApi } from '../services/api-custom-cbl'

function renderDefinitions(
  props: {
    discoveryQuery?: string
    includeMine?: boolean
    onIncludeMine?: () => void
  } = {},
) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <SharedDefinitions
          discoveryQuery={props.discoveryQuery ?? ''}
          position="/reading-lists?view=discover"
          includeMine={props.includeMine}
          onIncludeMine={props.onIncludeMine}
          embedded
        />
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

afterEach(() => {
  vi.restoreAllMocks()
})

describe('SharedDefinitions discovery states (#7355)', () => {
  it('distinguishes a pending shared list read from an empty one', async () => {
    vi.spyOn(customCBLApi, 'definitions').mockImplementation(
      () => new Promise<never>(() => undefined),
    )
    renderDefinitions()

    fireEvent.click(screen.getByRole('button', { name: 'Show shared lists' }))

    expect(await screen.findByRole('status')).toHaveTextContent('Loading shared lists…')
    expect(screen.queryByText('No shared lists yet.')).not.toBeInTheDocument()
  })

  it('offers Include my lists when the filtered result is empty', async () => {
    vi.spyOn(customCBLApi, 'definitions').mockResolvedValue({
      definitions: [],
      next_page_token: null,
    })
    const include = vi.fn()
    renderDefinitions({ discoveryQuery: 'Omega', onIncludeMine: include })

    fireEvent.click(screen.getByRole('button', { name: 'Show shared lists' }))

    expect(await screen.findByText('No matching shared lists.')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Include my lists' }))
    expect(include).toHaveBeenCalledTimes(1)
  })

  it('explains an empty result once the lists are included instead of offering the control twice', async () => {
    vi.spyOn(customCBLApi, 'definitions').mockResolvedValue({
      definitions: [],
      next_page_token: null,
    })
    renderDefinitions({ includeMine: true, discoveryQuery: 'Omega', onIncludeMine: vi.fn() })

    fireEvent.click(screen.getByRole('button', { name: 'Show shared lists' }))

    expect(
      await screen.findByText(
        'No shared lists match “Omega”, even with your lists included.',
      ),
    ).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Include my lists' })).not.toBeInTheDocument()
  })
})
