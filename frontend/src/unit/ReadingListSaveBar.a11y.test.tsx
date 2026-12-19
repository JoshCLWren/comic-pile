/**
 * Reading List save bar layout and accessibility contract (#6926).
 *
 * jsdom has no layout engine, so the viewport placement is asserted through the
 * bar's responsive classes; the browser spec covers the real geometry. The
 * accessible name, the live status that describes Save, tab order, the
 * measured spacer, the shell-published height that clears content after the
 * editor, and the no-network guarantee are asserted directly.
 */
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { act, render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import ReadingListEditorPage from '../pages/ReadingListEditorPage'
import { releaseSubscriptionsApi } from '../services/api-release-subscriptions'
import { issueCardsApi } from '../services/issueCardsApi'
import { existingList } from './fixtures/customCblFixture'
import { installReadingListTransport, listSummary, type ReadingListTransport } from './testUtils/readingListTransport'
import ReadingListSaveBar from '../components/ReadingListSaveBar'

function renderBar(overrides: Partial<Parameters<typeof ReadingListSaveBar>[0]> = {}) {
  const onSave = vi.fn()
  const onDiscard = vi.fn()
  const view = render(
    <ReadingListSaveBar dirty name="Weekly pulls" saving={false} saveFailed={false} saved={false} onSave={onSave} onDiscard={onDiscard} {...overrides} />,
  )
  return { ...view, onSave, onDiscard }
}

afterEach(() => {
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

describe('ReadingListSaveBar layout and accessibility (#6926)', () => {
  it('names the region and describes Save with the live status line', () => {
    renderBar()
    const region = screen.getByRole('region', { name: 'Reading List save actions' })
    const save = screen.getByRole('button', { name: 'Save changes' })
    expect(region).toContainElement(save)
    expect(save).toHaveAccessibleDescription('Unsaved changes')
    const status = document.getElementById(save.getAttribute('aria-describedby') ?? '')
    expect(status).toHaveAttribute('aria-live', 'polite')
  })

  it('keeps the description in step with the save outcome', () => {
    const { rerender } = renderBar({ saveFailed: true })
    expect(screen.getByRole('button', { name: 'Save changes' })).toHaveAccessibleDescription('Save failed')
    rerender(<ReadingListSaveBar dirty={false} name="Weekly pulls" saving={false} saveFailed={false} saved onSave={vi.fn()} onDiscard={vi.fn()} />)
    expect(screen.getByRole('button', { name: 'Save changes' })).toHaveAccessibleDescription('Changes saved')
  })

  it('reaches Discard before Save with the keyboard', async () => {
    const user = userEvent.setup()
    renderBar()
    await user.tab()
    expect(screen.getByRole('button', { name: 'Discard changes' })).toHaveFocus()
    await user.tab()
    expect(screen.getByRole('button', { name: 'Save changes' })).toHaveFocus()
  })

  it('shows a focus ring on every control and uses theme tokens only', () => {
    renderBar({ error: 'Someone else changed this list.', onRefresh: vi.fn() })
    const region = screen.getByRole('region', { name: 'Reading List save actions' })
    for (const button of screen.getAllByRole('button')) {
      expect(button.className).toContain('focus-visible:ring-2')
      expect(button.className).toContain('focus-visible:ring-[var(--theme-focus-ring)]')
    }
    expect(region.outerHTML).not.toMatch(/#[0-9a-fA-F]{3,8}\b|rgba?\(/)
  })

  it('sits above the mobile nav and safe area, and clears the sidebar from md up', () => {
    renderBar()
    const classes = screen.getByRole('region', { name: 'Reading List save actions' }).className.split(' ')
    expect(classes).toContain('bottom-[calc(var(--mobile-nav-height)+env(safe-area-inset-bottom))]')
    expect(classes).toContain('md:bottom-[max(1rem,env(safe-area-inset-bottom))]')
    // The expanded sidebar is w-72 (18rem): the card never grows past the space beside it.
    expect(classes).toContain('md:w-[min(30rem,calc(100vw-20rem))]')
  })

  it('grows the spacer with the bar so the last entry stays reachable', () => {
    const observers: Array<() => void> = []
    vi.stubGlobal('ResizeObserver', class {
      constructor(callback: () => void) { observers.push(callback) }
      observe() {}
      disconnect() {}
    })
    renderBar()
    const spacer = screen.getByTestId('reading-list-save-bar-spacer')
    expect(spacer.className).toContain('h-28')
    const region = screen.getByRole('region', { name: 'Reading List save actions' })
    Object.defineProperty(region, 'offsetHeight', { configurable: true, value: 164 })
    act(() => observers.forEach((notify) => notify()))
    expect(spacer.style.height).toBe('calc(164px + 1rem)')
  })

  it('publishes its measured height on the shell and removes it on unmount', () => {
    const observers: Array<() => void> = []
    vi.stubGlobal('ResizeObserver', class {
      constructor(callback: () => void) { observers.push(callback) }
      observe() {}
      disconnect() {}
    })
    const shell = document.createElement('div')
    shell.dataset.appShellReady = 'true'
    document.body.appendChild(shell)
    try {
      const { unmount } = renderBar()
      const region = screen.getByRole('region', { name: 'Reading List save actions' })
      Object.defineProperty(region, 'offsetHeight', { configurable: true, value: 96 })
      act(() => observers.forEach((notify) => notify()))
      expect(shell.dataset.savingBarHeight).toBe('true')
      expect(shell.style.getPropertyValue('--reading-list-save-bar-height')).toBe('96px')

      unmount()
      expect(shell.dataset.savingBarHeight).toBeUndefined()
      expect(shell.style.getPropertyValue('--reading-list-save-bar-height')).toBe('')
    } finally {
      shell.remove()
    }
  })

  it('reserves md+ page clearance mirroring the bar safe-area offset (#6926 F1)', () => {
    const layoutCss = readFileSync(resolve(__dirname, '../layout.css'), 'utf8')
    const desktopStart = layoutCss.indexOf('@media (min-width: 768px)')
    expect(desktopStart).toBeGreaterThanOrEqual(0)
    const desktopBlock = layoutCss.slice(
      desktopStart,
      layoutCss.indexOf('/* The authenticated Roll route', desktopStart),
    )
    expect(desktopBlock).toContain('[data-app-shell-ready][data-saving-bar-height] > main')
    // The bar sits at md:bottom-[max(1rem,env(safe-area-inset-bottom))]; the page
    // clearance must reserve that same offset, not a flat 1rem, or a bottom inset
    // above 1rem (iPad, landscape phone) leaves trailing content covered.
    expect(desktopBlock).toContain(
      'calc(\n      var(--reading-list-save-bar-height, 0px) + max(1rem, env(safe-area-inset-bottom))\n    )',
    )
    expect(desktopBlock).not.toContain('var(--reading-list-save-bar-height, 0px) + 1rem')
  })

  it('makes no network request while rendering or using the actions', async () => {
    const fetchSpy = vi.spyOn(globalThis, 'fetch')
    const user = userEvent.setup()
    const { onSave, onDiscard } = renderBar()
    await user.click(screen.getByRole('button', { name: 'Discard changes' }))
    await user.click(screen.getByRole('button', { name: 'Save changes' }))
    expect(onDiscard).toHaveBeenCalledTimes(1)
    expect(onSave).toHaveBeenCalledTimes(1)
    expect(fetchSpy).not.toHaveBeenCalled()
  })
})

/**
 * Issue #6926: page content that follows the Reading List editor must stay
 * reachable while the fixed save bar is mounted. The bar's in-flow spacer only
 * protects content inside the builder, so the trailing New releases section
 * (and trailing builder alerts) were covered at maximum scroll. The bar now
 * publishes its measured height on the shell; `layout.css` adds the clearance
 * to `<main>` and the marker comes off when the bar leaves.
 */
describe('Reading List editor page clearance (#6926)', () => {
  let transport: ReadingListTransport
  let shell: HTMLDivElement

  function renderEditorPage() {
    const client = new QueryClient({
      defaultOptions: {
        queries: { staleTime: 30_000, gcTime: 5 * 60_000, refetchOnWindowFocus: false, retry: false },
        mutations: { retry: false },
      },
    })
    return render(
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={['/reading-lists/9']}>
          <Routes>
            <Route path="/reading-lists/:id" element={<ReadingListEditorPage />} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>,
      { container: shell.appendChild(document.createElement('div')) },
    )
  }

  beforeEach(() => {
    vi.resetAllMocks()
    vi.spyOn(issueCardsApi, 'fetchCards').mockResolvedValue([])
    vi.spyOn(releaseSubscriptionsApi, 'list').mockResolvedValue([{
      source_id: 7, list_id: 9, thread_id: 500, external_identity_id: 1,
      provider_volume_id: 'v1', provider_title: 'Followed Volume',
      provider_publisher: 'Pub', provider_start_year: 2020, provider_issue_count: 40,
      enabled: true, last_synced_at: null,
    }])
    vi.spyOn(releaseSubscriptionsApi, 'candidates').mockResolvedValue({
      candidates: [{
        thread_id: 501, thread_title: 'Series 02 thread', external_identity_id: 2,
        provider_volume_id: 'v2', provider_title: 'Candidate Volume',
        provider_publisher: 'Pub', provider_start_year: 2021, provider_issue_count: 12,
        enableable: true,
      }],
    })
    shell = document.createElement('div')
    shell.dataset.appShellReady = 'true'
    document.body.appendChild(shell)
    transport = installReadingListTransport({
      'GET /api/v2/reading-lists': () => ({ data: [listSummary(existingList)] }),
      'GET /api/v2/reading-lists/9': () => ({ data: existingList }),
      'GET /api/v2/reading-lists/9/abandonments': () => ({ data: { operations: [] } }),
      'GET /api/v2/reading-lists/9/reader': () => ({
        data: { entries: existingList.entries.map((entry) => ({ ...entry, availability: 'available', explanation: null })) },
      }),
      'GET /api/v2/reading-lists/9/replacement-snapshots/latest': () => ({ status: 404, data: { detail: 'No reversible replacement' } }),
      'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
      'POST /api/v2/queue-exclusions/status:check': () => ({ data: { excluded_thread_ids: [], active_thread_ids: [] } }),
    })
  })

  afterEach(() => {
    const unhandled = transport.ledger.unhandled()
    transport.restore()
    vi.restoreAllMocks()
    shell.remove()
    expect(unhandled).toEqual([])
  })

  it('keeps the trailing New releases section reachable and adds no request for the bar', async () => {
    const fetchSpy = vi.spyOn(globalThis, 'fetch')
    const view = renderEditorPage()
    await screen.findByText('Starman #55')
    const bar = await screen.findByTestId('reading-list-save-bar')
    // Everything after the editor is on the page and operable while the bar is up.
    expect(screen.getByRole('heading', { name: 'New releases' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Follow Candidate Volume' })).toBeInTheDocument()
    expect(bar).toBeInTheDocument()
    // The mounted bar added no shell clearance marker before any measurement in
    // jsdom (offsetHeight is 0), and rendering itself issued no fetch.
    expect(shell.dataset.savingBarHeight).toBeUndefined()
    expect(fetchSpy).not.toHaveBeenCalled()
    view.unmount()
  })

  it('publishes the measured height to the shell and clears it when the editor unmounts', async () => {
    const observers: Array<() => void> = []
    vi.stubGlobal('ResizeObserver', class {
      constructor(callback: () => void) { observers.push(callback) }
      observe() {}
      disconnect() {}
    })
    const view = renderEditorPage()
    await screen.findByText('Starman #55')
    const bar = await screen.findByTestId('reading-list-save-bar')
    act(() => {
      Object.defineProperty(bar, 'offsetHeight', { configurable: true, value: 164 })
      observers.forEach((notify) => notify())
    })
    expect(shell.dataset.savingBarHeight).toBe('true')
    expect(shell.style.getPropertyValue('--reading-list-save-bar-height')).toBe('164px')
    expect(screen.getByTestId('reading-list-save-bar-spacer').style.height).toBe('calc(164px + 1rem)')

    view.unmount()
    await waitFor(() => expect(shell.dataset.savingBarHeight).toBeUndefined())
    expect(shell.style.getPropertyValue('--reading-list-save-bar-height')).toBe('')
  })
})
