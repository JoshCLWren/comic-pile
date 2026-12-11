import { useRef, useState } from 'react'
import { useNavigate } from 'react-router-dom'
import api from '../services/api'
import { useAuth } from '../contexts/AuthContext'
import {
  getAppliedAppearanceMode,
  readStoredAppearanceMode,
  resolveAppearanceMode,
  selectAppearanceMode,
  SYSTEM_COLOR_SCHEME_QUERY,
  type AppearanceMode,
} from '../appearance'
import { useMatchMedia } from '../utils/responsive'

const APPEARANCE_OPTIONS = [
  { value: 'system', label: 'System' },
  { value: 'light', label: 'Light' },
  { value: 'dark', label: 'Dark' },
] as const satisfies ReadonlyArray<{ value: AppearanceMode; label: string }>

export default function SettingsPage() {
  const { authState, logout } = useAuth()
  const navigate = useNavigate()
  const user = authState.user
  const systemPrefersDark = useMatchMedia(SYSTEM_COLOR_SCHEME_QUERY)
  const [appearanceMode, setAppearanceMode] = useState<AppearanceMode>(
    () => getAppliedAppearanceMode().preference ?? readStoredAppearanceMode(),
  )
  const [appearanceSaveFailed, setAppearanceSaveFailed] = useState(false)
  const appearanceOptionRefs = useRef<Array<HTMLButtonElement | null>>([])

  const resolvedAppearance = resolveAppearanceMode(appearanceMode, systemPrefersDark)
  const resolvedLabel = resolvedAppearance === 'light' ? 'Light' : 'Dark'

  const chooseAppearance = (next: AppearanceMode) => {
    const { persisted } = selectAppearanceMode(next)
    setAppearanceMode(next)
    setAppearanceSaveFailed(!persisted)
  }

  // Radiogroup keyboard pattern: arrows move and select, Home/End jump.
  const handleAppearanceKeyDown = (index: number) => (event: React.KeyboardEvent<HTMLButtonElement>) => {
    let nextIndex: number | null = null
    if (event.key === 'ArrowRight' || event.key === 'ArrowDown') {
      nextIndex = (index + 1) % APPEARANCE_OPTIONS.length
    } else if (event.key === 'ArrowLeft' || event.key === 'ArrowUp') {
      nextIndex = (index - 1 + APPEARANCE_OPTIONS.length) % APPEARANCE_OPTIONS.length
    } else if (event.key === 'Home') {
      nextIndex = 0
    } else if (event.key === 'End') {
      nextIndex = APPEARANCE_OPTIONS.length - 1
    }
    if (nextIndex === null) return
    event.preventDefault()
    chooseAppearance(APPEARANCE_OPTIONS[nextIndex].value)
    appearanceOptionRefs.current[nextIndex]?.focus()
  }

  const handleLogout = async () => {
    try {
      await api.post('/v2/auth/logout', null, { skipAuthRedirect: true })
    } catch (err: unknown) {
      console.error('Logout API failed:', err)
    }
    logout()
    navigate('/login')
  }

  return (
    <div className="space-y-6">
      <header className="space-y-1">
        <h1 className="text-2xl font-black text-[var(--theme-text-primary)]">Settings</h1>
        <p className="text-sm text-[var(--theme-text-muted)]">
          Manage your account and review the preferences Comic Pile currently supports.
        </p>
      </header>

      <section aria-labelledby="settings-account" className="surface-panel rounded-2xl p-4 md:p-5">
        <h2 id="settings-account" className="text-base font-bold text-[var(--theme-text-primary)]">Account</h2>
        <dl className="mt-4 space-y-3 text-sm">
          <div className="flex items-start justify-between gap-4 border-b border-[var(--theme-border)] pb-3">
            <dt className="text-[var(--theme-text-muted)]">Username</dt>
            <dd className="font-medium text-[var(--theme-text-primary)]">{user?.username ?? '—'}</dd>
          </div>
          {user?.email ? (
            <div className="flex items-start justify-between gap-4 border-b border-[var(--theme-border)] pb-3">
              <dt className="text-[var(--theme-text-muted)]">Email</dt>
              <dd className="font-medium text-[var(--theme-text-primary)] break-all text-right">{user.email}</dd>
            </div>
          ) : null}
          <div className="flex items-center justify-between gap-4 pt-1">
            <div>
              <p className="font-medium text-[var(--theme-text-primary)]">Sign out</p>
              <p className="text-xs text-[var(--theme-text-muted)]">End this session on this device.</p>
            </div>
            <button
              type="button"
              onClick={handleLogout}
              className="min-h-11 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-4 text-sm font-medium text-[var(--theme-text-primary)] transition-colors hover:bg-[var(--theme-bg-hover)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
            >
              Sign out
            </button>
          </div>
        </dl>
      </section>

      <section aria-labelledby="settings-appearance" className="surface-panel rounded-2xl p-4 md:p-5">
        <h2 id="settings-appearance" className="text-base font-bold text-[var(--theme-text-primary)]">Appearance</h2>
        <p className="mt-1 text-sm text-[var(--theme-text-muted)]">
          Night Shift in Light or Dark. System follows your device appearance; Light and Dark stay as chosen.
        </p>
        <div
          role="radiogroup"
          aria-labelledby="settings-appearance"
          className="mt-4 flex flex-wrap gap-2"
        >
          {APPEARANCE_OPTIONS.map((option, index) => {
            const selected = appearanceMode === option.value
            return (
              <button
                key={option.value}
                ref={(element) => {
                  appearanceOptionRefs.current[index] = element
                }}
                type="button"
                role="radio"
                aria-checked={selected}
                tabIndex={selected ? 0 : -1}
                onClick={() => chooseAppearance(option.value)}
                onKeyDown={handleAppearanceKeyDown(index)}
                className={
                  selected
                    ? 'min-h-11 rounded-xl border border-transparent bg-[var(--theme-primary-action)] px-4 text-sm font-medium text-[var(--theme-primary-action-text)] transition-colors focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]'
                    : 'min-h-11 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-4 text-sm font-medium text-[var(--theme-text-primary)] transition-colors hover:bg-[var(--theme-bg-hover)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]'
                }
              >
                {option.label}
              </button>
            )
          })}
        </div>
        <p aria-live="polite" className="mt-3 text-xs text-[var(--theme-text-muted)]">
          {`Showing ${resolvedLabel} now.${appearanceMode === 'system' ? ' System follows your device.' : ''}`}
          {appearanceSaveFailed
            ? ' This device could not save the choice, so it applies for this visit only.'
            : ''}
        </p>
      </section>

      <section aria-labelledby="settings-preferences" className="surface-panel rounded-2xl p-4 md:p-5">
        <h2 id="settings-preferences" className="text-base font-bold text-[var(--theme-text-primary)]">Preferences</h2>
        <div className="mt-4 space-y-3 text-sm">
          <div className="flex items-center justify-between gap-4">
            <div>
              <p className="font-medium text-[var(--theme-text-primary)]">Reduced motion</p>
              <p className="text-xs text-[var(--theme-text-muted)]">Comic Pile follows your device accessibility setting.</p>
            </div>
            <span className="rounded-full border border-[var(--theme-border)] px-3 py-1 text-xs font-medium text-[var(--theme-text-muted)]">System</span>
          </div>
        </div>
      </section>
    </div>
  )
}
