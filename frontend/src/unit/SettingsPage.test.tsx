import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import SettingsPage from '../pages/SettingsPage'

const mockLogout = vi.fn()
const mockNavigate = vi.fn()
const mockPost = vi.fn()

vi.mock('../contexts/AuthContext', () => ({
  useAuth: () => ({ authState: { user: { username: 'reader', email: 'reader@example.com' }, status: 'authenticated' }, logout: mockLogout }),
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
  })

  it('shows supported account and preference information', () => {
    render(<MemoryRouter><SettingsPage /></MemoryRouter>)
    expect(screen.getByRole('heading', { name: 'Settings' })).toBeInTheDocument()
    expect(screen.getByText('reader')).toBeInTheDocument()
    expect(screen.getByText('reader@example.com')).toBeInTheDocument()
    expect(screen.getByText('Night Shift')).toBeInTheDocument()
    expect(screen.getByText('System')).toBeInTheDocument()
  })

  it('signs out through the supported logout action', async () => {
    render(<MemoryRouter><SettingsPage /></MemoryRouter>)
    const user = userEvent.setup()
    await user.click(screen.getByRole('button', { name: 'Sign out' }))
    expect(mockPost).toHaveBeenCalledWith('/v2/auth/logout', null, { skipAuthRedirect: true })
    expect(mockLogout).toHaveBeenCalled()
    expect(mockNavigate).toHaveBeenCalledWith('/login')
  })
})
