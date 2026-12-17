import { useEffect, useRef, useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { authApi } from '../services/api-auth'
import { useAuth } from '../contexts/AuthContext'
import { preferencesApi } from '../services/api-preferences'
import type { ReadingListMode } from '../services/api-custom-cbl'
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
import { presetBaseColors, type CustomPaletteColors } from '../customPalette'
import AppearanceChoices from '../components/AppearanceChoices'
import AppearanceCustomizer from '../components/AppearanceCustomizer'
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

export default function SettingsPage() {
  const { authState, logout } = useAuth()
  const navigate = useNavigate()
  const user = authState.user
  const systemPrefersDark = useMatchMedia(SYSTEM_COLOR_SCHEME_QUERY)
  const [appearance, setAppearance] = useState<AppearancePreference>(() => {
    const stored = readStoredAppearancePreference()
    const applied = getAppliedAppearance()
    if (!applied.preference) return stored
    const preference: AppearancePreference = {
      mode: applied.preference,
      palette: applied.palette ?? DEFAULT_APPEARANCE_PALETTE,
    }
    if (stored.custom) preference.custom = stored.custom
    return preference
  })
  const [appearanceSaveFailed, setAppearanceSaveFailed] = useState(false)
  const [customizerOpen, setCustomizerOpen] = useState(false)
  const modeOptionRefs = useRef<Array<HTMLButtonElement | null>>([])
  const paletteOptionRefs = useRef<Array<HTMLButtonElement | null>>([])
  const [defaultListMode, setDefaultListMode] = useState<ReadingListMode>('strict')
  useEffect(() => {
    let cancelled = false
    preferencesApi.get().then((prefs: any) => {
      if (!cancelled && prefs?.default_reading_list_mode) {
        setDefaultListMode(prefs.default_reading_list_mode)
      }
    }).catch(() => {})
    return () => { cancelled = true }
  }, [])
  const saveDefaultListMode = async (mode: ReadingListMode) => {
    setDefaultListMode(mode)
    try {
      // SAFETY: server expects the exact shape it returns in preferences; the mode is a valid ReadingListMode
      await preferencesApi.patch({ default_reading_list_mode: mode } as any)
    } catch {
      // Keep the local choice visible; a later reload will reconcile.
    }
  }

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
  const currentPreference = (): AppearancePreference => {
    const applied = getAppliedAppearance()
    if (!applied.preference) return appearance
    const current: AppearancePreference = {
      mode: applied.preference,
      palette: applied.palette ?? DEFAULT_APPEARANCE_PALETTE,
    }
    if (appearance.custom) current.custom = appearance.custom
    return current
  }

  const chooseAppearance = (next: Partial<AppearancePreference>) => {
    const preference = { ...currentPreference(), ...next }
    const { persisted } = selectAppearancePreference(preference)
    setAppearance(preference)
    setAppearanceSaveFailed(!persisted)
  }

  const saveCustomPalette = (
    variant: 'light' | 'dark',
    colors: CustomPaletteColors,
  ): boolean => {
    const current = currentPreference()
    const preset = presetBaseColors(current.palette, variant)
    const custom = { ...current.custom }
    if (
      colors.paper === preset.paper &&
      colors.ink === preset.ink &&
      colors.action === preset.action &&
      colors.order === preset.order
    ) {
      // Saving the preset colors is a reset: drop the override so the variant
      // follows the preset again instead of pinning a copy of it.
      delete custom[variant]
    } else {
      custom[variant] = colors
    }
    const preference: AppearancePreference = { ...current }
    if (Object.keys(custom).length > 0) preference.custom = custom
    else delete preference.custom
    const { persisted } = selectAppearancePreference(preference)
    setAppearance(preference)
    setAppearanceSaveFailed(!persisted)
    return persisted
  }

  const handleLogout = async () => {
    try {
      await authApi.logout()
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
          {appearance.custom?.[resolvedAppearance]
            ? ` Custom ${resolvedLabel.toLowerCase()} colors are active.`
            : ''}
          {appearance.mode === 'system' ? ' System follows your device.' : ''}
          {appearanceSaveFailed
            ? ' This device could not save the choice, so it applies for this visit only.'
            : ''}
        </p>
        <button
          type="button"
          aria-expanded={customizerOpen}
          onClick={() => setCustomizerOpen((open) => !open)}
          className="mt-3 min-h-11 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-4 text-sm font-medium text-[var(--theme-text-primary)] transition-colors hover:bg-[var(--theme-bg-hover)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
        >
          {customizerOpen ? 'Hide custom palette' : 'Customize from preset'}
        </button>
        {customizerOpen ? (
          <AppearanceCustomizer
            initialVariant={resolvedAppearance}
            palette={appearance.palette}
            paletteLabel={paletteLabel}
            custom={appearance.custom}
            onSave={saveCustomPalette}
            onClose={() => setCustomizerOpen(false)}
          />
        ) : null}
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
          <div className="flex items-start justify-between gap-4">
            <div>
              <label htmlFor="default-reading-list-mode" className="font-medium text-[var(--theme-text-primary)]">Default reading list order</label>
              <p className="text-xs text-[var(--theme-text-muted)]">Used for new manual lists and adopted CBL lists. Existing lists keep their own mode.</p>
            </div>
            <select
              id="default-reading-list-mode"
              value={defaultListMode}
              onChange={(e) => {
                // SAFETY: the select options are hardcoded to 'strict', 'loose', 'unordered' which are valid ReadingListMode values
                const next = e.target.value as ReadingListMode
                if (next === 'strict' || next === 'loose' || next === 'unordered') void saveDefaultListMode(next)
              }}
              className="min-h-11 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 text-sm text-[var(--theme-text-primary)]"
            >
              <option value="strict">Strict</option>
              <option value="loose">Loose</option>
              <option value="unordered">Any order</option>
            </select>
          </div>
        </div>
      </section>
    </div>
  )
}
