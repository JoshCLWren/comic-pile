import { useEffect, useRef, useState, type KeyboardEvent } from 'react'
import { useNavigate } from 'react-router-dom'
import api from '../services/api'
import { useAuth } from '../contexts/AuthContext'
import {
  APPEARANCE_STORAGE_KEY,
  DEFAULT_APPEARANCE_PALETTE,
  getAppliedAppearance,
  readStoredAppearancePreference,
  resolveAppearanceMode,
  selectAppearancePreference,
  SYSTEM_COLOR_SCHEME_QUERY,
  type AppearanceMode,
  type AppearancePalette,
  type AppearancePreference,
} from '../appearance'
import { useMatchMedia } from '../utils/responsive'

const APPEARANCE_OPTIONS = [
  { value: 'system', label: 'System' },
  { value: 'light', label: 'Light' },
  { value: 'dark', label: 'Dark' },
] as const satisfies ReadonlyArray<{ value: AppearanceMode; label: string }>

const PALETTE_OPTIONS = [
  { value: 'night-shift', label: 'Monokai Pro' },
  { value: 'newsprint', label: 'Newsprint' },
] as const satisfies ReadonlyArray<{ value: AppearancePalette; label: string }>

interface ChoiceOption<T extends string> {
  value: T
  label: string
}

/**
 * Shared radiogroup for the independent mode and palette choices: arrows move
 * and select, Home/End jump, and focus follows the checked option.
 */
function AppearanceChoices<T extends string>({
  labelId,
  options,
  selected,
  optionRefs,
  onSelect,
}: {
  labelId: string
  options: ReadonlyArray<ChoiceOption<T>>
  selected: T
  optionRefs: { current: Array<HTMLButtonElement | null> }
  onSelect: (value: T) => void
}) {
  const handleKeyDown = (index: number) => (event: KeyboardEvent<HTMLButtonElement>) => {
    let nextIndex: number | null = null
    if (event.key === 'ArrowRight' || event.key === 'ArrowDown') {
      nextIndex = (index + 1) % options.length
    } else if (event.key === 'ArrowLeft' || event.key === 'ArrowUp') {
      nextIndex = (index - 1 + options.length) % options.length
    } else if (event.key === 'Home') {
      nextIndex = 0
    } else if (event.key === 'End') {
      nextIndex = options.length - 1
    }
    if (nextIndex === null) return
    event.preventDefault()
    onSelect(options[nextIndex].value)
    optionRefs.current[nextIndex]?.focus()
  }

  return (
    <div role="radiogroup" aria-labelledby={labelId} className="mt-3 flex flex-wrap gap-2">
      {options.map((option, index) => {
        const isSelected = selected === option.value
        return (
          <button
            key={option.value}
            ref={(element) => {
              optionRefs.current[index] = element
            }}
            type="button"
            role="radio"
            aria-checked={isSelected}
            tabIndex={isSelected ? 0 : -1}
            onClick={() => onSelect(option.value)}
            onKeyDown={handleKeyDown(index)}
            className={
              isSelected
                ? 'min-h-11 rounded-xl border border-transparent bg-[var(--theme-primary-action)] px-4 text-sm font-medium text-[var(--theme-primary-action-text)] transition-colors focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]'
                : 'min-h-11 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-4 text-sm font-medium text-[var(--theme-text-primary)] transition-colors hover:bg-[var(--theme-bg-hover)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]'
            }
          >
            {option.label}
          </button>
        )
      })}
    </div>
  )
}

export default function SettingsPage() {
  const { authState, logout } = useAuth()
  const navigate = useNavigate()
  const user = authState.user
  const systemPrefersDark = useMatchMedia(SYSTEM_COLOR_SCHEME_QUERY)
  const [appearance, setAppearance] = useState<AppearancePreference>(() => {
    const applied = getAppliedAppearance()
    if (applied.preference) {
      return { mode: applied.preference, palette: applied.palette ?? DEFAULT_APPEARANCE_PALETTE }
    }
    return readStoredAppearancePreference()
  })
  const [appearanceSaveFailed, setAppearanceSaveFailed] = useState(false)
  const modeOptionRefs = useRef<Array<HTMLButtonElement | null>>([])
  const paletteOptionRefs = useRef<Array<HTMLButtonElement | null>>([])

  // Another tab's choice is applied to the document and storage by
  // initializeAppearance; mirror it here so this mounted page cannot merge a
  // later selection into stale state and overwrite it.
  useEffect(() => {
    const onStorage = (event: StorageEvent) => {
      if (event.key === APPEARANCE_STORAGE_KEY || event.key === null) {
        setAppearance(readStoredAppearancePreference())
      }
    }
    window.addEventListener('storage', onStorage)
    return () => window.removeEventListener('storage', onStorage)
  }, [])

  const resolvedAppearance = resolveAppearanceMode(appearance.mode, systemPrefersDark)
  const resolvedLabel = resolvedAppearance === 'light' ? 'Light' : 'Dark'
  const paletteLabel =
    PALETTE_OPTIONS.find((option) => option.value === appearance.palette)?.label ?? 'Monokai Pro'

  // Mode and palette are independent: choosing one keeps the other. Merge
  // against the preference currently applied to the document (not the state
  // captured when this page mounted) so an external change is never undone.
  const chooseAppearance = (next: Partial<AppearancePreference>) => {
    const applied = getAppliedAppearance()
    const current: AppearancePreference = applied.preference
      ? { mode: applied.preference, palette: applied.palette ?? DEFAULT_APPEARANCE_PALETTE }
      : appearance
    const preference = { ...current, ...next }
    const { persisted } = selectAppearancePreference(preference)
    setAppearance(preference)
    setAppearanceSaveFailed(!persisted)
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
          Choose a mode and a built-in palette. System follows your device appearance; Light and Dark stay as
          chosen.
        </p>
        <AppearanceChoices
          labelId="settings-appearance"
          options={APPEARANCE_OPTIONS}
          selected={appearance.mode}
          optionRefs={modeOptionRefs}
          onSelect={(mode) => chooseAppearance({ mode })}
        />
        <p
          id="settings-appearance-palette"
          className="mt-4 text-sm font-medium text-[var(--theme-text-primary)]"
        >
          Palette
        </p>
        <AppearanceChoices
          labelId="settings-appearance-palette"
          options={PALETTE_OPTIONS}
          selected={appearance.palette}
          optionRefs={paletteOptionRefs}
          onSelect={(palette) => chooseAppearance({ palette })}
        />
        <p aria-live="polite" className="mt-3 text-xs text-[var(--theme-text-muted)]">
          {`Showing ${resolvedLabel} with the ${paletteLabel} palette.`}
          {appearance.mode === 'system' ? ' System follows your device.' : ''}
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
