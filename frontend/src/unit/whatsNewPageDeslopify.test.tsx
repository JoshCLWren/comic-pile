import '@testing-library/jest-dom/vitest'
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { render, screen } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import WhatsNewPage, { RELEASE_PAGE_SIZE } from '../pages/WhatsNewPage'
import { releasesApi, type Release } from '../services/api-releases'

vi.mock('../services/api-releases', () => ({
  releasesApi: {
    list: vi.fn(),
  },
}))

const api = vi.mocked(releasesApi)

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

beforeEach(() => {
  vi.clearAllMocks()
})

describe('WhatsNewPage presentation (issue #6403)', () => {
  it('renders day sections and release cards without nested bordered panels', async () => {
    api.list.mockResolvedValue({
      releases: [release({ id: 10 })],
      total: 1,
      limit: RELEASE_PAGE_SIZE,
      offset: 0,
    })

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
    api.list.mockRejectedValueOnce(new Error('release API unavailable'))
    renderPage()

    const message = await screen.findByText('release API unavailable')
    expect(message.className).toContain('text-[var(--theme-text-primary)]')

    const retry = screen.getByRole('button', { name: 'Try again' })
    expect(retry.className).toContain('bg-[var(--theme-primary-action)]')
  })

  it('renders loading and empty states as plain text', async () => {
    let resolveList: ((value: { releases: Release[]; total: number; limit: number; offset: number }) => void) | undefined
    api.list.mockImplementation(() => new Promise(resolve => { resolveList = resolve }))

    renderPage()
    const loadingStatus = screen.getByRole('status')
    expect(loadingStatus).toHaveTextContent('Loading release notes')
    expect(loadingStatus.tagName).toBe('P')
    expect(loadingStatus.className).not.toMatch(/border|bg-/)

    resolveList?.({ releases: [], total: 0, limit: RELEASE_PAGE_SIZE, offset: 0 })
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
