/**
 * Per-browser appearance (#6639 mode, #6647 palette): System, Light, or Dark
 * plus an independently selected built-in palette.
 *
 * The preference is browser-local only — no server signal, cross-device sync,
 * API, or migration is involved. Loads never write storage; only an explicit
 * Settings choice persists. The inline pre-paint script in `index.html`
 * mirrors this resolution so the first paint already carries the resolved
 * mode and palette; keep the two in sync.
 */

export const APPEARANCE_MODES = ['system', 'light', 'dark'] as const
export const APPEARANCE_PALETTES = ['night-shift', 'monokai-pro'] as const

export type AppearanceMode = (typeof APPEARANCE_MODES)[number]
export type ResolvedAppearanceMode = 'light' | 'dark'
export type AppearancePalette = (typeof APPEARANCE_PALETTES)[number]

/**
 * The stable internal ID of the existing default palette. Its Dark colors and
 * Light base are the `:root` token set; a mode-only or corrupt-palette record
 * resolves here without changing the mode.
 */
export const DEFAULT_APPEARANCE_PALETTE: AppearancePalette = 'night-shift'

export const APPEARANCE_STORAGE_KEY = 'comic-pile-appearance:v1'
export const APPEARANCE_STORAGE_VERSION = 1
export const APPEARANCE_PREFERENCE_ATTRIBUTE = 'data-appearance-preference'
export const APPEARANCE_RESOLVED_ATTRIBUTE = 'data-appearance-mode'
export const APPEARANCE_PALETTE_ATTRIBUTE = 'data-appearance-palette'
export const SYSTEM_COLOR_SCHEME_QUERY = '(prefers-color-scheme: dark)'

const APPEARANCE_MODE_SET: ReadonlySet<string> = new Set(APPEARANCE_MODES)

/**
 * Pre-#5980 palettes were all dark schemes stored under this key. A browser
 * carrying one has an identified existing dark choice; it maps to explicit
 * Dark here without resurrecting the retired palettes or `data-theme`.
 */
const LEGACY_THEME_STORAGE_KEY = 'comic-pile-theme'
const LEGACY_DARK_THEME_IDS = new Set(['classic', 'ink-gold', 'command-center'])

export interface AppearanceStorage {
  getItem: (key: string) => string | null
  setItem: (key: string, value: string) => void
}

export interface AppearancePreference {
  mode: AppearanceMode
  palette: AppearancePalette
}

function defaultStorage(): AppearanceStorage | undefined {
  try {
    return typeof localStorage !== 'undefined' ? localStorage : undefined
  } catch {
    // Accessing the storage global itself can throw when storage is blocked.
    return undefined
  }
}

export function isAppearanceMode(value: unknown): value is AppearanceMode {
  return value === 'system' || value === 'light' || value === 'dark'
}

export function isResolvedAppearanceMode(value: unknown): value is ResolvedAppearanceMode {
  return value === 'light' || value === 'dark'
}

export function isAppearancePalette(value: unknown): value is AppearancePalette {
  return APPEARANCE_PALETTES.some((palette) => palette === value)
}

interface StoredAppearanceRecord {
  version?: number
  mode?: AppearanceMode
  palette?: AppearancePalette
}

/**
 * Parse a versioned stored preference. Unknown versions, unknown modes and
 * malformed JSON are corrupt for this build and yield `null`. A missing or
 * unknown palette is not corrupt: the record keeps its mode and resolves the
 * palette to the stable default, so mode-only records from #6639 migrate
 * without losing the reader's choice.
 */
export function parseStoredAppearancePreference(
  raw: string | null | undefined,
): AppearancePreference | null {
  if (!raw) return null
  try {
    // SAFETY: JSON.parse returns `any`. The decoder below only compares the
    // named fields against the storage version and the known literals, so
    // arrays and primitives fail those comparisons; null payloads throw on
    // property access and are rejected by the enclosing catch.
    const record = JSON.parse(raw) as StoredAppearanceRecord
    if (record.version !== APPEARANCE_STORAGE_VERSION) return null
    if (!isAppearanceMode(record.mode)) return null
    return {
      mode: record.mode,
      palette: isAppearancePalette(record.palette)
        ? record.palette
        : DEFAULT_APPEARANCE_PALETTE,
    }
  } catch {
    return null
  }
}

/**
 * Resolve the stored preference without ever throwing:
 * valid versioned record, then an identified legacy dark choice, then the
 * System fallback. The System fallback covers fresh browsers and existing
 * unmarked browsers (visited while Night Shift was fixed, so no choice was
 * ever recorded) — those are indistinguishable and are documented as System
 * in the visual grammar. Corrupt or unavailable storage also lands here.
 */
export function readStoredAppearancePreference(
  storage: AppearanceStorage | undefined = defaultStorage(),
): AppearancePreference {
  if (!storage) return { mode: 'system', palette: DEFAULT_APPEARANCE_PALETTE }
  try {
    const stored = parseStoredAppearancePreference(storage.getItem(APPEARANCE_STORAGE_KEY))
    if (stored) return stored
    const legacy = storage.getItem(LEGACY_THEME_STORAGE_KEY)
    if (legacy !== null && LEGACY_DARK_THEME_IDS.has(legacy)) {
      return { mode: 'dark', palette: DEFAULT_APPEARANCE_PALETTE }
    }
  } catch {
    return { mode: 'system', palette: DEFAULT_APPEARANCE_PALETTE }
  }
  return { mode: 'system', palette: DEFAULT_APPEARANCE_PALETTE }
}

export function resolveAppearanceMode(
  mode: AppearanceMode,
  prefersDark: boolean,
): ResolvedAppearanceMode {
  if (mode === 'system') return prefersDark ? 'dark' : 'light'
  return mode
}

export function systemPrefersDark(): boolean {
  try {
    return window.matchMedia(SYSTEM_COLOR_SCHEME_QUERY).matches
  } catch {
    return false
  }
}

/** Apply a preference to the document root and return the resolved mode. */
export function applyAppearancePreference(
  preference: AppearancePreference,
  prefersDark: boolean = systemPrefersDark(),
): ResolvedAppearanceMode {
  const resolved = resolveAppearanceMode(preference.mode, prefersDark)
  if (typeof document !== 'undefined') {
    const root = document.documentElement
    root.setAttribute(APPEARANCE_PREFERENCE_ATTRIBUTE, preference.mode)
    root.setAttribute(APPEARANCE_RESOLVED_ATTRIBUTE, resolved)
    root.setAttribute(APPEARANCE_PALETTE_ATTRIBUTE, preference.palette)
    root.style.colorScheme = resolved
  }
  return resolved
}

export function persistAppearancePreference(
  preference: AppearancePreference,
  storage: AppearanceStorage | undefined = defaultStorage(),
): boolean {
  if (
    !storage ||
    !APPEARANCE_MODE_SET.has(preference.mode) ||
    !isAppearancePalette(preference.palette)
  ) {
    return false
  }
  try {
    storage.setItem(
      APPEARANCE_STORAGE_KEY,
      JSON.stringify({
        version: APPEARANCE_STORAGE_VERSION,
        mode: preference.mode,
        palette: preference.palette,
      }),
    )
    return true
  } catch {
    return false
  }
}

export interface AppearanceSelection {
  preference: AppearancePreference
  resolved: ResolvedAppearanceMode
  persisted: boolean
}

/** Persist (best effort) and apply an explicit Settings choice immediately. */
export function selectAppearancePreference(
  preference: AppearancePreference,
  storage: AppearanceStorage | undefined = defaultStorage(),
): AppearanceSelection {
  const persisted = persistAppearancePreference(preference, storage)
  const resolved = applyAppearancePreference(preference)
  return { preference, resolved, persisted }
}

export interface AppliedAppearance {
  preference: AppearanceMode | null
  palette: AppearancePalette | null
  resolved: ResolvedAppearanceMode | null
}

/** Read the currently applied attributes, tolerating absent or stale values. */
export function getAppliedAppearance(): AppliedAppearance {
  if (typeof document === 'undefined') {
    return { preference: null, palette: null, resolved: null }
  }
  const root = document.documentElement
  const preference = root.getAttribute(APPEARANCE_PREFERENCE_ATTRIBUTE)
  const palette = root.getAttribute(APPEARANCE_PALETTE_ATTRIBUTE)
  const resolved = root.getAttribute(APPEARANCE_RESOLVED_ATTRIBUTE)
  return {
    preference: isAppearanceMode(preference) ? preference : null,
    palette: isAppearancePalette(palette) ? palette : null,
    resolved: isResolvedAppearanceMode(resolved) ? resolved : null,
  }
}

/**
 * Apply the stored preference for this session and keep a System preference
 * following OS changes (explicit Light/Dark never move). Another tab's
 * choice is picked up through the storage event. The selected palette is
 * retained whenever only the mode changes. Returns a cleanup function.
 */
export function initializeAppearance(
  storage: AppearanceStorage | undefined = defaultStorage(),
): () => void {
  if (typeof document === 'undefined') return () => undefined

  let preference = readStoredAppearancePreference(storage)
  applyAppearancePreference(preference)

  const cleanups: Array<() => void> = []

  if (typeof window !== 'undefined') {
    try {
      const query = window.matchMedia(SYSTEM_COLOR_SCHEME_QUERY)
      const onSystemChange = () => {
        const applied = getAppliedAppearance()
        const mode = applied.preference ?? preference.mode
        if (mode === 'system') {
          applyAppearancePreference(
            { mode: 'system', palette: applied.palette ?? preference.palette },
            query.matches,
          )
        }
      }
      try {
        query.addEventListener('change', onSystemChange)
        cleanups.push(() => query.removeEventListener('change', onSystemChange))
      } catch {
        // Older implementations expose only the deprecated listener API.
        query.addListener(onSystemChange)
        cleanups.push(() => query.removeListener(onSystemChange))
      }
    } catch {
      // No live OS tracking; the applied mode still renders readably.
    }
  }

  if (typeof window !== 'undefined') {
    const onStorage = (event: StorageEvent) => {
      if (event.key === APPEARANCE_STORAGE_KEY || event.key === null) {
        preference = readStoredAppearancePreference(storage)
        applyAppearancePreference(preference)
      }
    }
    window.addEventListener('storage', onStorage)
    cleanups.push(() => window.removeEventListener('storage', onStorage))
  }

  return () => {
    for (const cleanup of cleanups) cleanup()
  }
}
