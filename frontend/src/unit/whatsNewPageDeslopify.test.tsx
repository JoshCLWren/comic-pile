import '@testing-library/jest-dom/vitest'
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { render, screen, waitFor } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { afterEach, describe, expect, it } from 'vitest'
import WhatsNewPage, { RELEASE_PAGE_SIZE } from '../pages/WhatsNewPage'
import api from '../services/api'
import type { Release, ReleaseListResponse } from '../services/api-releases'
import { installNetworkLedger, type LedgerResponse } from '../test/network-budget/requestLedger'

const originalAdapter = api.defaults.adapter

/** Serve the release list read with `answer`. */
function serveReleases(answer: () => LedgerResponse | Promise<LedgerResponse>) {
  installNetworkLedger(api, { handlers: { 'GET /api/v2/releases': answer } })
}

function renderPage() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  const Wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  )
  return render(<WhatsNewPage />, { wrapper: Wrapper })
}

function release(overrides: Partial<Release> = {}): Release {
  // SAFETY: the release fixture supplies only the fields the changelog list reads
  return {
    id: 1,
    released_at: '2026-08-11T20:00:00Z',
    category: 'Queue',
    title: 'Queue cards open details',
    summary: 'Selecting a Queue card now opens its thread details reliably.',
    body: null,
    sort_order: 0,
    created_at: '2026-08-11T20:00:00Z',
    updated_at: '2026-08-11T20:00:00Z',
    ...overrides,
  } as Release
}

afterEach(() => {
  api.defaults.adapter = originalAdapter
})

describe('WhatsNewPage presentation (issue #6403)', () => {
  it('renders day sections and release cards without nested bordered panels', async () => {
    serveReleases(() => ({
      data: { releases: [release({ id: 10 })], total: 1, limit: RELEASE_PAGE_SIZE, next_cursor: null },
    }))

    renderPage()
    expect(await screen.findByText('Queue cards open details')).toBeInTheDocument()

    const section = document.querySelector('section[aria-labelledby^="release-day-"]')
    expect(section).not.toBeNull()
    expect(section?.className).not.toMatch(/border/)

    const card = screen.getByText('Queue cards open details').closest('article')
    expect(card).not.toBeNull()
    expect(card?.className).not.toMatch(/border/)
  })

  it('uses primary text for the error message and the shared primary retry action', async () => {
    serveReleases(() => ({ status: 503, data: { detail: 'release API unavailable' } }))
    renderPage()

    const message = await screen.findByText('Request failed with status code 503')
    expect(message.className).toContain('text-[var(--theme-text-primary)]')

    const retry = screen.getByRole('button', { name: 'Try again' })
    expect(retry.className).toContain('bg-[var(--theme-primary-action)]')
  })

  it('renders loading and empty states as plain text', async () => {
    let resolveList: ((value: ReleaseListResponse) => void) | undefined
    serveReleases(() => new Promise<LedgerResponse>(resolve => {
      resolveList = data => resolve({ data })
    }))

    renderPage()
    const loadingStatus = screen.getByRole('status')
    expect(loadingStatus).toHaveTextContent('Loading release notes')
    expect(loadingStatus.tagName).toBe('P')
    expect(loadingStatus.className).not.toMatch(/border|bg-/)

    await waitFor(() => expect(resolveList).toBeDefined())
    resolveList?.({ releases: [], total: 0, limit: RELEASE_PAGE_SIZE, next_cursor: null })
    const emptyState = await screen.findByText('No release notes have been published yet.')
    expect(emptyState).toBeInTheDocument()
    expect(emptyState.tagName).toBe('P')
    expect(emptyState.className).not.toMatch(/border|bg-/)
  })

  it('does not pass an eyebrow to the shared page frame', () => {
    const source = readFileSync(resolve(__dirname, '../pages/WhatsNewPage.tsx'), 'utf-8')
    expect(source).not.toMatch(/eyebrow/)
  })
})
