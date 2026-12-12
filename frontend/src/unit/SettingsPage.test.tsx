import { useEffect } from 'react'
import { act, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import SettingsPage from '../pages/SettingsPage'
import { APPEARANCE_STORAGE_KEY, initializeAppearance } from '../appearance'

const mockLogout = vi.fn()
const mockNavigate = vi.fn()
const mockPost = vi.fn()
interface TestAuthUser {
  username: string
  email?: string
}

interface TestAuthUserHolder {
  current: TestAuthUser | null
}

const authUser = vi.hoisted((): TestAuthUserHolder => ({
  current: { username: 'reader', email: 'reader@example.com' },
}))

vi.mock('../contexts/AuthContext', () => ({
  useAuth: () => ({ authState: { user: authUser.current, status: 'authenticated' }, logout: mockLogout }),
}))
vi.mock('react-router-dom', async (importOriginal) => {
  const actual = await importOriginal<typeof import('react-router-dom')>()
  return { ...actual, useNavigate: () => mockNavigate }
})
vi.mock('../services/api', () => ({ default: { post: (...args: unknown[]) => mockPost(...args) } }))

describe('SettingsPage', () => {
  beforeEach(() => {
    mockLogout.mockReset()
    mockNavigate.mockReset()
    mockPost.mockReset()
    mockPost.mockResolvedValue({})
    authUser.current = { username: 'reader', email: 'reader@example.com' }
    localStorage.clear()
    document.documentElement.removeAttribute('data-appearance-preference')
    document.documentElement.removeAttribute('data-appearance-mode')
    document.documentElement.removeAttribute('data-appearance-palette')
    document.documentElement.style.colorScheme = ''
  })

  it('shows supported account and preference information', () => {
    render(<MemoryRouter><SettingsPage /></MemoryRouter>)
    expect(screen.getByRole('heading', { name: 'Settings' })).toBeInTheDocument()
    expect(screen.getByText('reader')).toBeInTheDocument()
    expect(screen.getByText('reader@example.com')).toBeInTheDocument()
    expect(screen.getByText(/Choose a mode and a built-in palette/)).toBeInTheDocument()
    expect(screen.getByRole('radio', { name: 'System' })).toHaveAttribute('aria-checked', 'true')
    expect(screen.getByRole('radio', { name: 'Light' })).toHaveAttribute('aria-checked', 'false')
    expect(screen.getByRole('radio', { name: 'Dark' })).toHaveAttribute('aria-checked', 'false')
    expect(screen.getByRole('radiogroup', { name: 'Palette' })).toBeInTheDocument()
    expect(screen.getByRole('radio', { name: 'Monokai Pro' })).toHaveAttribute('aria-checked', 'true')
    expect(screen.getByRole('radio', { name: 'Newsprint' })).toHaveAttribute('aria-checked', 'false')
    expect(screen.getByText(/Showing Light with the Monokai Pro palette\. System follows your device\./)).toBeInTheDocument()
  })

  it('persists an explicit appearance choice and applies it immediately', async () => {
    render(<MemoryRouter><SettingsPage /></MemoryRouter>)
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
    render(<MemoryRouter><SettingsPage /></MemoryRouter>)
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
      return <MemoryRouter><SettingsPage /></MemoryRouter>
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
    render(<MemoryRouter><SettingsPage /></MemoryRouter>)
    expect(screen.getByRole('radio', { name: 'Dark' })).toHaveAttribute('aria-checked', 'true')
    expect(screen.getByRole('radio', { name: 'Monokai Pro' })).toHaveAttribute('aria-checked', 'true')
  })

  it('falls back to System when the stored preference is corrupt', () => {
    localStorage.setItem('comic-pile-appearance:v1', '{corrupt')
    render(<MemoryRouter><SettingsPage /></MemoryRouter>)
    expect(screen.getByRole('radio', { name: 'System' })).toHaveAttribute('aria-checked', 'true')
    expect(screen.getByRole('radio', { name: 'Monokai Pro' })).toHaveAttribute('aria-checked', 'true')
  })

  it('moves selection with arrow keys and keeps focus on the radio group', async () => {
    render(<MemoryRouter><SettingsPage /></MemoryRouter>)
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
      render(<MemoryRouter><SettingsPage /></MemoryRouter>)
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
    render(<MemoryRouter><SettingsPage /></MemoryRouter>)
    const user = userEvent.setup()
    await user.click(screen.getByRole('button', { name: 'Sign out' }))
    expect(mockPost).toHaveBeenCalledWith('/v2/auth/logout', null, { skipAuthRedirect: true })
    expect(mockLogout).toHaveBeenCalled()
    expect(mockNavigate).toHaveBeenCalledWith('/login')
  })

  it('omits the email row when the account has no email', () => {
    authUser.current = { username: 'reader' }
    render(<MemoryRouter><SettingsPage /></MemoryRouter>)
    expect(screen.getByText('reader')).toBeInTheDocument()
    expect(screen.queryByText('Email')).not.toBeInTheDocument()
  })

  it('shows a placeholder username when no user is loaded', () => {
    authUser.current = null
    render(<MemoryRouter><SettingsPage /></MemoryRouter>)
    expect(screen.getByText('—')).toBeInTheDocument()
    expect(screen.queryByText('Email')).not.toBeInTheDocument()
  })

  it('still clears local auth and leaves the page when the logout request fails', async () => {
    const consoleError = vi.spyOn(console, 'error').mockImplementation(() => {})
    mockPost.mockRejectedValue(new Error('network down'))
    render(<MemoryRouter><SettingsPage /></MemoryRouter>)
    const user = userEvent.setup()
    await user.click(screen.getByRole('button', { name: 'Sign out' }))
    expect(consoleError).toHaveBeenCalledWith('Logout API failed:', expect.any(Error))
    expect(mockLogout).toHaveBeenCalledTimes(1)
    expect(mockNavigate).toHaveBeenCalledWith('/login')
    consoleError.mockRestore()
  })
})
