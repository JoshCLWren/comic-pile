import { useEffect } from 'react'
import { act, cleanup, render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter, useLocation } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import SettingsPage from '../pages/SettingsPage'
import { queryClient } from '../query/queryClient'
import { rollKeys } from '../query/rollKeys'
import { AuthProvider } from '../App'
import { APPEARANCE_STORAGE_KEY, initializeAppearance } from '../appearance'
import { clearAccessToken, setAccessToken } from '../services/api'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'

interface TestAuthUser {
  username: string
  email?: string
}

let transport: ReadingListTransport
let servedUser: TestAuthUser | null
let logoutResponder: () => LedgerResponse | Promise<LedgerResponse>

function logoutCalls() { return transport.calls('POST /api/v2/auth/logout') }

function LocationProbe() {
  const location = useLocation()
  return <output data-testid="location">{location.pathname}</output>
}

beforeEach(() => {
  servedUser = { username: 'reader', email: 'reader@example.com' }
  logoutResponder = () => ({ data: {} })
  localStorage.clear()
  setAccessToken('test-token')
  let specialFaces = false
  let selectionAnimationPreference = 'auto'
  const selectionAnimationUnlock = { completed_reads: 0, distinct_series_read: 0, completed_roll_count: 0, unlocked: ['die', 'wheel'] }
  const handlers: HandlerMap = {
    'GET /api/v2/users/me/preferences': () => ({ data: { user_id: 1, liked_threshold: 4, special_faces_enabled: specialFaces, selection_animation_preference: selectionAnimationPreference, selection_animation_unlock: selectionAnimationUnlock } }),
    'PATCH /api/v2/users/me/preferences': (request) => {
      if (request.body === '{"special_faces_enabled":true}') specialFaces = true
      if (request.body === '{"special_faces_enabled":false}') specialFaces = false
      const body = request.body
      if (body && String(body).includes('selection_animation_preference')) {
        const parsed: unknown = JSON.parse(String(body))
        // SAFETY: test mock reads the known PATCH body shape sent by this component.
        const value = (parsed as { selection_animation_preference?: string }).selection_animation_preference
        if (value) selectionAnimationPreference = value
      }
      return { data: { user_id: 1, liked_threshold: 3, special_faces_enabled: specialFaces, selection_animation_preference: selectionAnimationPreference, selection_animation_unlock: selectionAnimationUnlock } }
    },
    'GET /api/v2/auth/me': () => servedUser
      ? { data: servedUser }
      : { status: 401, data: { detail: 'unauthenticated' } },
    'POST /api/v2/auth/logout': () => logoutResponder(),
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  cleanup()
  transport.restore()
  clearAccessToken()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

describe('SettingsPage', () => {
  beforeEach(() => {
    localStorage.clear()
    document.documentElement.removeAttribute('data-appearance-preference')
    document.documentElement.removeAttribute('data-appearance-mode')
    document.documentElement.removeAttribute('data-appearance-palette')
    document.documentElement.style.colorScheme = ''
  })

  it('shows supported account and preference information', async () => {
    render(<MemoryRouter><AuthProvider><SettingsPage /><LocationProbe /></AuthProvider></MemoryRouter>)
    expect(screen.getByRole('heading', { name: 'Settings' })).toBeInTheDocument()
    expect(await screen.findByText('reader')).toBeInTheDocument()
    expect(await screen.findByText('reader@example.com')).toBeInTheDocument()
    expect(screen.getByText(/Choose a mode and a built-in palette/)).toBeInTheDocument()
    expect(screen.getByRole('radio', { name: 'System' })).toHaveAttribute('aria-checked', 'true')
    expect(screen.getByRole('radio', { name: 'Light' })).toHaveAttribute('aria-checked', 'false')
    expect(screen.getByRole('radio', { name: 'Dark' })).toHaveAttribute('aria-checked', 'false')
    expect(screen.getByRole('radiogroup', { name: 'Palette' })).toBeInTheDocument()
    expect(screen.getByRole('radio', { name: 'Monokai Pro' })).toHaveAttribute('aria-checked', 'true')
    expect(screen.getByRole('radio', { name: 'Newsprint' })).toHaveAttribute('aria-checked', 'false')
    expect(screen.getByText(/Showing Light with the Monokai Pro palette\. System follows your device\./)).toBeInTheDocument()
  })

  it('saves a half-step liked line through the account preference API', async () => {
    render(<MemoryRouter><AuthProvider><SettingsPage /></AuthProvider></MemoryRouter>)
    const line = await screen.findByRole('combobox', { name: 'Liked it' })
    await waitFor(() => expect(line).toHaveValue('4'))
    await userEvent.setup().selectOptions(line, '3')
    await waitFor(() => expect(line).toHaveValue('3'))
    expect(transport.ledger.requests()).toContainEqual(expect.objectContaining({
      method: 'PATCH', path: '/api/v2/users/me/preferences', body: '{"liked_threshold":3}',
    }))
  })

  it('saves only the reader’s special-face setting and makes the next die and face plan reload', async () => {
    queryClient.setQueryData(rollKeys.dieState(), { die: 6 })
    queryClient.setQueryData(rollKeys.eligibleIssueIdsAll(), { issue_ids: [10] })
    render(<MemoryRouter><AuthProvider><SettingsPage /></AuthProvider></MemoryRouter>)
    const toggle = await screen.findByRole('checkbox', { name: 'Special dice faces' })
    await waitFor(() => expect(toggle).toBeEnabled())
    expect(toggle).not.toBeChecked()
    const user = userEvent.setup()
    await user.click(toggle)
    await waitFor(() => expect(toggle).toBeChecked())
    expect(queryClient.getQueryState(rollKeys.dieState())?.isInvalidated).toBe(true)
    expect(queryClient.getQueryState(rollKeys.eligibleIssueIdsAll())?.isInvalidated).toBe(true)
    await user.click(toggle)
    await waitFor(() => expect(toggle).not.toBeChecked())
    expect(transport.ledger.requests().filter(r => r.method === 'PATCH').map(r => r.body))
      .toEqual(['{"special_faces_enabled":true}', '{"special_faces_enabled":false}'])
  })

  it('saves a selection animation preference', async () => {
    render(<MemoryRouter><AuthProvider><SettingsPage /></AuthProvider></MemoryRouter>)
    const select = await screen.findByRole('combobox', { name: 'Animation preference' })
    await waitFor(() => expect(select).toHaveValue('auto'))
    await userEvent.setup().selectOptions(select, 'wheel')
    await waitFor(() => expect(select).toHaveValue('wheel'))
    expect(transport.ledger.requests()).toContainEqual(expect.objectContaining({
      method: 'PATCH', path: '/api/v2/users/me/preferences', body: '{"selection_animation_preference":"wheel"}',
    }))
  })

  it('previews an unlocked selection animation without rolling', async () => {
    render(<MemoryRouter><AuthProvider><SettingsPage /></AuthProvider></MemoryRouter>)
    const select = await screen.findByRole('combobox', { name: 'Animation preference' })
    await waitFor(() => expect(select).toHaveValue('auto'))

    const preview = screen.getByRole('button', { name: 'Preview Prize wheel' })
    expect(screen.queryByRole('button', { name: 'Preview Longbox flip' })).not.toBeInTheDocument()
    await userEvent.setup().click(preview)

    expect(await screen.findByTestId('selection-wheel')).toBeInTheDocument()
    expect(screen.getByRole('heading', { name: 'Preview: Prize wheel' })).toBeInTheDocument()
    expect(transport.ledger.requests().filter(r => r.method === 'PATCH')).toEqual([])
  })

  it('persists an explicit appearance choice and applies it immediately', async () => {
    render(<MemoryRouter><AuthProvider><SettingsPage /><LocationProbe /></AuthProvider></MemoryRouter>)
    const user = userEvent.setup()

    await user.click(screen.getByRole('radio', { name: 'Light' }))
    expect(screen.getByRole('radio', { name: 'Light' })).toHaveAttribute('aria-checked', 'true')
    expect(JSON.parse(localStorage.getItem('comic-pile-appearance:v1') ?? '')).toEqual({
      version: 1,
      mode: 'light',
      palette: 'night-shift',
    })
    expect(document.documentElement.getAttribute('data-appearance-preference')).toBe('light')
    expect(document.documentElement.getAttribute('data-appearance-mode')).toBe('light')
    expect(screen.getByText(/Showing Light with the Monokai Pro palette\./)).toBeInTheDocument()

    await user.click(screen.getByRole('radio', { name: 'Dark' }))
    expect(screen.getByRole('radio', { name: 'Dark' })).toHaveAttribute('aria-checked', 'true')
    expect(document.documentElement.getAttribute('data-appearance-mode')).toBe('dark')
    expect(screen.getByText(/Showing Dark with the Monokai Pro palette\./)).toBeInTheDocument()
  })

  it('changes palette independently of mode and keeps both choices', async () => {
    render(<MemoryRouter><AuthProvider><SettingsPage /><LocationProbe /></AuthProvider></MemoryRouter>)
    const user = userEvent.setup()

    await user.click(screen.getByRole('radio', { name: 'Newsprint' }))
    expect(screen.getByRole('radio', { name: 'Newsprint' })).toHaveAttribute('aria-checked', 'true')
    expect(screen.getByRole('radio', { name: 'System' })).toHaveAttribute('aria-checked', 'true')
    expect(document.documentElement.getAttribute('data-appearance-palette')).toBe('newsprint')
    expect(JSON.parse(localStorage.getItem('comic-pile-appearance:v1') ?? '')).toEqual({
      version: 1,
      mode: 'system',
      palette: 'newsprint',
    })

    await user.click(screen.getByRole('radio', { name: 'Light' }))
    expect(screen.getByRole('radio', { name: 'Newsprint' })).toHaveAttribute('aria-checked', 'true')
    expect(screen.getByRole('radio', { name: 'Light' })).toHaveAttribute('aria-checked', 'true')
    expect(JSON.parse(localStorage.getItem('comic-pile-appearance:v1') ?? '')).toEqual({
      version: 1,
      mode: 'light',
      palette: 'newsprint',
    })
  })

  it('mirrors another tab\'s applied preference before merging an independent change', async () => {
    function SettingsWithAppearance() {
      useEffect(() => initializeAppearance(), [])
      return <MemoryRouter><AuthProvider><SettingsPage /><LocationProbe /></AuthProvider></MemoryRouter>
    }

    localStorage.setItem(
      APPEARANCE_STORAGE_KEY,
      JSON.stringify({ version: 1, mode: 'system', palette: 'night-shift' }),
    )
    render(<SettingsWithAppearance />)
    const user = userEvent.setup()
    expect(screen.getByRole('radio', { name: 'Monokai Pro' })).toHaveAttribute('aria-checked', 'true')

    // Another tab selects Newsprint: storage changes and the storage event
    // reaches both initializeAppearance and this mounted Settings page.
    const external = JSON.stringify({ version: 1, mode: 'system', palette: 'newsprint' })
    localStorage.setItem(APPEARANCE_STORAGE_KEY, external)
    act(() => {
      window.dispatchEvent(
        new StorageEvent('storage', { key: APPEARANCE_STORAGE_KEY, newValue: external }),
      )
    })
    expect(screen.getByRole('radio', { name: 'Newsprint' })).toHaveAttribute('aria-checked', 'true')
    expect(document.documentElement.getAttribute('data-appearance-palette')).toBe('newsprint')

    // Changing only the mode must merge into the externally applied palette,
    // not restore the palette captured when Settings mounted.
    await user.click(screen.getByRole('radio', { name: 'Dark' }))
    expect(screen.getByRole('radio', { name: 'Newsprint' })).toHaveAttribute('aria-checked', 'true')
    expect(JSON.parse(localStorage.getItem(APPEARANCE_STORAGE_KEY) ?? '')).toEqual({
      version: 1,
      mode: 'dark',
      palette: 'newsprint',
    })
    expect(document.documentElement.getAttribute('data-appearance-palette')).toBe('newsprint')
  })

  it('restores a stored explicit choice on mount', () => {
    localStorage.setItem('comic-pile-appearance:v1', JSON.stringify({ version: 1, mode: 'dark' }))
    render(<MemoryRouter><AuthProvider><SettingsPage /><LocationProbe /></AuthProvider></MemoryRouter>)
    expect(screen.getByRole('radio', { name: 'Dark' })).toHaveAttribute('aria-checked', 'true')
    expect(screen.getByRole('radio', { name: 'Monokai Pro' })).toHaveAttribute('aria-checked', 'true')
  })

  it('falls back to System when the stored preference is corrupt', () => {
    localStorage.setItem('comic-pile-appearance:v1', '{corrupt')
    render(<MemoryRouter><AuthProvider><SettingsPage /><LocationProbe /></AuthProvider></MemoryRouter>)
    expect(screen.getByRole('radio', { name: 'System' })).toHaveAttribute('aria-checked', 'true')
    expect(screen.getByRole('radio', { name: 'Monokai Pro' })).toHaveAttribute('aria-checked', 'true')
  })

  it('moves selection with arrow keys and keeps focus on the radio group', async () => {
    render(<MemoryRouter><AuthProvider><SettingsPage /><LocationProbe /></AuthProvider></MemoryRouter>)
    const user = userEvent.setup()
    const system = screen.getByRole('radio', { name: 'System' })
    system.focus()

    await user.keyboard('{ArrowRight}')
    expect(screen.getByRole('radio', { name: 'Light' })).toHaveAttribute('aria-checked', 'true')
    expect(screen.getByRole('radio', { name: 'Light' })).toHaveFocus()

    await user.keyboard('{ArrowRight}')
    expect(screen.getByRole('radio', { name: 'Dark' })).toHaveAttribute('aria-checked', 'true')
    expect(screen.getByRole('radio', { name: 'Dark' })).toHaveFocus()

    await user.keyboard('{ArrowLeft}')
    expect(screen.getByRole('radio', { name: 'Light' })).toHaveAttribute('aria-checked', 'true')

    await user.keyboard('{Home}')
    expect(screen.getByRole('radio', { name: 'System' })).toHaveAttribute('aria-checked', 'true')
    expect(screen.getByRole('radio', { name: 'System' })).toHaveFocus()
  })

  it('keeps the choice for the visit and says so when saving is unavailable', async () => {
    const setItem = vi.spyOn(Storage.prototype, 'setItem').mockImplementation((key: string, _value: string) => {
      if (key === 'comic-pile-appearance:v1') throw new Error('storage disabled')
      return undefined
    })
    try {
      render(<MemoryRouter><AuthProvider><SettingsPage /><LocationProbe /></AuthProvider></MemoryRouter>)
      const user = userEvent.setup()
      await user.click(screen.getByRole('radio', { name: 'Dark' }))
      expect(screen.getByRole('radio', { name: 'Dark' })).toHaveAttribute('aria-checked', 'true')
      expect(document.documentElement.getAttribute('data-appearance-mode')).toBe('dark')
      expect(screen.getByText(/could not save the choice, so it applies for this visit only/)).toBeInTheDocument()
    } finally {
      setItem.mockRestore()
    }
  })

  it('signs out through the supported logout action', async () => {
    render(<MemoryRouter><AuthProvider><SettingsPage /><LocationProbe /></AuthProvider></MemoryRouter>)
    const user = userEvent.setup()
    await user.click(screen.getByRole('button', { name: 'Sign out' }))
    await waitFor(() => expect(logoutCalls()).toHaveLength(1))
    await waitFor(() => expect(screen.getByTestId('location')).toHaveTextContent('/login'))
    expect(screen.queryByText('reader@example.com')).not.toBeInTheDocument()
  })

  it('omits the email row when the account has no email', async () => {
    servedUser = { username: 'reader' }
    render(<MemoryRouter><AuthProvider><SettingsPage /><LocationProbe /></AuthProvider></MemoryRouter>)
    expect(await screen.findByText('reader')).toBeInTheDocument()
    expect(screen.queryByText('Email')).not.toBeInTheDocument()
  })

  it('shows a placeholder username when no user is loaded', () => {
    servedUser = null
    render(<MemoryRouter><AuthProvider><SettingsPage /><LocationProbe /></AuthProvider></MemoryRouter>)
    expect(screen.getByText('—')).toBeInTheDocument()
    expect(screen.queryByText('Email')).not.toBeInTheDocument()
  })

  it('still clears local auth and leaves the page when the logout request fails', async () => {
    const consoleError = vi.spyOn(console, 'error').mockImplementation(() => {})
    logoutResponder = () => { throw new Error('network down') }
    render(<MemoryRouter><AuthProvider><SettingsPage /><LocationProbe /></AuthProvider></MemoryRouter>)
    const user = userEvent.setup()
    await user.click(screen.getByRole('button', { name: 'Sign out' }))
    expect(consoleError).toHaveBeenCalledWith('Logout API failed:', expect.any(Error))
    expect(logoutCalls()).toHaveLength(1)
    await waitFor(() => expect(screen.getByTestId('location')).toHaveTextContent('/login'))
    consoleError.mockRestore()
  })
})

describe('SettingsPage custom palette editor (#6642)', () => {
  const lightCustom = { paper: '#f5efe0', ink: '#24201d', action: '#8a1f3d', order: '#5a3f8a' }
  const darkCustom = { paper: '#182521', ink: '#f1f5ea', action: '#e9c77e', order: '#d5c5f3' }

  beforeEach(() => {
    localStorage.clear()
    document.documentElement.removeAttribute('data-appearance-preference')
    document.documentElement.removeAttribute('data-appearance-mode')
    document.documentElement.removeAttribute('data-appearance-palette')
    document.documentElement.removeAttribute('data-appearance-custom')
    document.documentElement.style.cssText = ''
  })

  async function openEditor() {
    const user = userEvent.setup()
    render(<MemoryRouter><AuthProvider><SettingsPage /><LocationProbe /></AuthProvider></MemoryRouter>)
    await user.click(screen.getByRole('button', { name: 'Customize from preset' }))
    return user
  }

  async function replaceColor(user: ReturnType<typeof userEvent.setup>, label: string, value: string) {
    const input = screen.getByLabelText(label)
    await user.clear(input)
    await user.type(input, value)
  }

  it('shows the four editable roles and both preview variants', async () => {
    await openEditor()
    for (const label of ['Paper / background', 'Ink / text', 'Accent / action', 'Reading-order accent']) {
      expect(screen.getByLabelText(label)).toBeInTheDocument()
    }
    expect(screen.getByRole('radio', { name: 'Dark preview' })).toBeInTheDocument()
    expect(screen.getByRole('radio', { name: 'Light preview' })).toHaveAttribute('aria-checked', 'true')
    expect(screen.getByText('Preview (unsaved)')).toBeInTheDocument()
    expect(screen.getByText('Saved on this browser')).toBeInTheDocument()
    // Both samples use the exact same cover art.
    const covers = screen.getAllByTestId('palette-preview-cover')
    expect(covers.length).toBeGreaterThanOrEqual(2)
    expect(new Set(covers.map((cover) => cover.getAttribute('src'))).size).toBe(1)
  })

  it('rejects an invalid color and disables Save until it is readable again', async () => {
    const user = await openEditor()
    await user.click(screen.getByRole('radio', { name: 'Dark preview' }))
    await replaceColor(user, 'Ink / text', '#12')
    expect(screen.getByLabelText('Ink / text')).toHaveAttribute('aria-invalid', 'true')
    expect(screen.getByText(/Needs a hex color/)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Save palette' })).toBeDisabled()

    await replaceColor(user, 'Ink / text', '#888888')
    await replaceColor(user, 'Paper / background', '#777777')
    const pairIssue = screen.getByText('Ink / text on Paper / background').closest('li')
    expect(pairIssue?.textContent).toMatch(/needs 4\.5:1/)
    expect(pairIssue?.textContent).toMatch(/Try ink #[0-9a-f]{6}/)
    expect(screen.getByRole('button', { name: 'Save palette' })).toBeDisabled()

    // Recovery: a contrasting pair re-enables the shared primary action.
    await replaceColor(user, 'Ink / text', '#f1f5ea')
    await replaceColor(user, 'Paper / background', '#182521')
    expect(screen.getByRole('button', { name: 'Save palette' })).toBeEnabled()
  })

  it('saves only a validated local copy and applies it immediately', async () => {
    const user = await openEditor()
    await replaceColor(user, 'Paper / background', lightCustom.paper)
    await replaceColor(user, 'Ink / text', lightCustom.ink)
    await replaceColor(user, 'Accent / action', lightCustom.action)
    await replaceColor(user, 'Reading-order accent', lightCustom.order)
    expect(screen.getByLabelText('Paper / background')).toHaveValue(lightCustom.paper)
    expect(screen.getByLabelText('Ink / text')).toHaveValue(lightCustom.ink)
    expect(screen.getByLabelText('Accent / action')).toHaveValue(lightCustom.action)
    expect(screen.getByLabelText('Reading-order accent')).toHaveValue(lightCustom.order)
    await user.click(screen.getByRole('button', { name: 'Save palette' }))

    expect(JSON.parse(localStorage.getItem(APPEARANCE_STORAGE_KEY) ?? '')).toEqual({
      version: 1,
      mode: 'system',
      palette: 'night-shift',
      custom: { light: lightCustom },
    })
    expect(document.documentElement.getAttribute('data-appearance-custom')).toBe('light')
    expect(document.documentElement.style.getPropertyValue('--theme-bg-page')).toBe(lightCustom.paper)
    expect(screen.getByText(/Saved the light custom palette to this browser\./)).toBeInTheDocument()
  })

  it('Cancel discards the draft and reopens the persisted choice', async () => {
    const user = await openEditor()
    await replaceColor(user, 'Ink / text', '#123456')
    await user.click(screen.getByRole('button', { name: 'Cancel' }))
    expect(localStorage.getItem(APPEARANCE_STORAGE_KEY)).toBeNull()

    await user.click(screen.getByRole('button', { name: 'Customize from preset' }))
    expect(screen.getByLabelText('Ink / text')).toHaveValue('#2b282c')
  })

  it('edits Light and Dark independently and keeps the application mode', async () => {
    const user = await openEditor()
    await replaceColor(user, 'Paper / background', lightCustom.paper)
    await replaceColor(user, 'Ink / text', lightCustom.ink)
    await replaceColor(user, 'Accent / action', lightCustom.action)
    await replaceColor(user, 'Reading-order accent', lightCustom.order)
    await user.click(screen.getByRole('button', { name: 'Save palette' }))

    expect(JSON.parse(localStorage.getItem(APPEARANCE_STORAGE_KEY) ?? '').custom.light).toEqual(lightCustom)
    await user.click(screen.getByRole('radio', { name: 'Dark preview' }))
    await replaceColor(user, 'Paper / background', darkCustom.paper)
    await replaceColor(user, 'Ink / text', darkCustom.ink)
    await user.click(screen.getByRole('button', { name: 'Save palette' }))

    const stored = JSON.parse(localStorage.getItem(APPEARANCE_STORAGE_KEY) ?? '')
    expect(stored.mode).toBe('system')
    expect(stored.custom.light).toEqual(lightCustom)
    expect(stored.custom.dark).toEqual({ ...darkCustom, action: '#9cdbe9', order: '#c1a7f5' })

    // The app mode is unchanged by the preview switch; choosing Dark applies
    // the Dark custom variant.
    expect(document.documentElement.getAttribute('data-appearance-preference')).toBe('system')
    await user.click(screen.getByRole('radio', { name: 'Dark' }))
    expect(document.documentElement.getAttribute('data-appearance-mode')).toBe('dark')
    expect(document.documentElement.style.getPropertyValue('--theme-bg-page')).toBe(darkCustom.paper)
  })

  it('resets only the edited variant to its preset', async () => {
    localStorage.setItem(
      APPEARANCE_STORAGE_KEY,
      JSON.stringify({ version: 1, mode: 'system', palette: 'night-shift', custom: { light: lightCustom, dark: darkCustom } }),
    )
    const user = await openEditor()
    expect(screen.getByLabelText('Paper / background')).toHaveValue(lightCustom.paper)

    await user.click(screen.getByRole('button', { name: 'Reset to preset' }))
    expect(screen.getByLabelText('Paper / background')).toHaveValue('#faf3e6')
    await user.click(screen.getByRole('button', { name: 'Save palette' }))

    expect(JSON.parse(localStorage.getItem(APPEARANCE_STORAGE_KEY) ?? '')).toEqual({
      version: 1,
      mode: 'system',
      palette: 'night-shift',
      custom: { dark: darkCustom },
    })
  })
})
