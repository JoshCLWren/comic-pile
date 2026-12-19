import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { SharedDefinitions } from '../components/readingLists/SharedDefinitions'
import { customCBLApi, type DefinitionSummary } from '../services/api-custom-cbl'

function definition(overrides: Partial<DefinitionSummary> = {}): DefinitionSummary {
  return {
    id: 42,
    definition_key: 'omega',
    name: 'Omega adapted',
    mode: 'strict',
    revision: 'r1',
    is_authority: false,
    authority_user_id: 1,
    created_at: 'v1',
    updated_at: 'v1',
    entry_count: 3,
    adopter_count: 1,
    my_resolved_entry_count: 1,
    my_unresolved_reference_count: 0,
    source_cbl_source_list_id: 91,
    source_path: 'Marvel/Events/Omega.cbl',
    ...overrides,
  }
}

function renderDefinitions(
  definitions: DefinitionSummary[],
  sources: { id: number; name: string | null; source_path?: string | null }[] = [],
) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  vi.spyOn(customCBLApi, 'definitions').mockResolvedValue({ definitions, next_page_token: null })
  const utils = render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <SharedDefinitions
          discoveryQuery=""
          position="/reading-lists?view=discover"
          sources={sources}
        />
      </MemoryRouter>
    </QueryClientProvider>,
  )
  // The shared panel starts collapsed in every mode (#7355 / A2): reveal it
  // before asserting on the links it contains.
  fireEvent.click(utils.getByRole('button', { name: 'Show shared lists' }))
  return utils
}

afterEach(() => {
  vi.restoreAllMocks()
})

describe('SharedDefinitions source link titles', () => {
  it('uses a friendlier file title instead of the raw stored source path', async () => {
    renderDefinitions([definition()])

    const link = await screen.findByRole('link', { name: 'Omega' })
    expect(link).toHaveAttribute('href', '/reading-lists?view=discover&list=91')
    expect(screen.queryByText(/Marvel\/Events|\.cbl/)).not.toBeInTheDocument()
  })

  it('uses the displayed catalog title from the current page when it matches', async () => {
    renderDefinitions(
      [definition({ source_path: 'Marvel/Omega.cbl' })],
      [{ id: 91, name: '[Marvel] [2024] Omega run.cbl', source_path: 'Marvel/Omega.cbl' }],
    )

    expect(await screen.findByRole('link', { name: 'Omega run' })).toBeInTheDocument()
    expect(screen.queryByText(/\[Marvel\]|\.cbl/)).not.toBeInTheDocument()
  })

  it('falls back to a plain label when no source title can be shown', async () => {
    renderDefinitions([definition({ source_cbl_source_list_id: 93, source_path: null })])

    expect(await screen.findByRole('link', { name: 'View original source' })).toBeInTheDocument()
  })
})

describe('SharedDefinitions embedded Discover open state (#7355 / A2)', () => {
  it('starts collapsed in embedded mode and opens only on request', async () => {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    vi.spyOn(customCBLApi, 'definitions').mockResolvedValue({ definitions: [definition()], next_page_token: null })
    render(
      <QueryClientProvider client={client}>
        <MemoryRouter>
          <SharedDefinitions
            discoveryQuery="omega"
            position="/reading-lists?view=discover"
            embedded
          />
        </MemoryRouter>
      </QueryClientProvider>,
    )

    // Collapsed by default even with a discovery query: no Adopt row, button
    // offers to show the panel (#7355 / A2).
    expect(screen.getByRole('button', { name: 'Show shared lists' })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Adopt' })).not.toBeInTheDocument()

    // The reader requests it: the panel expands and the Adopt row appears.
    fireEvent.click(screen.getByRole('button', { name: 'Show shared lists' }))
    expect(await screen.findByRole('button', { name: 'Adopt' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Hide shared lists' })).toBeInTheDocument()
  })
})
