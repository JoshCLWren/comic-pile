/**
 * Per-browser Night Shift appearance mode (#6639): System, Light, or Dark.
 *
 * The preference is browser-local only — no server signal, cross-device sync,
 * API, or migration is involved. Loads never write storage; only an explicit
 * Settings choice persists. The inline pre-paint script in `index.html`
 * mirrors this resolution so the first paint already carries the resolved
 * mode; keep the two in sync.
 */

export const APPEARANCE_MODES = ['system', 'light', 'dark'] as const

export type AppearanceMode = (typeof APPEARANCE_MODES)[number]
export type ResolvedAppearanceMode = 'light' | 'dark'

export const APPEARANCE_STORAGE_KEY = 'comic-pile-appearance:v1'
export const APPEARANCE_STORAGE_VERSION = 1
export const APPEARANCE_PREFERENCE_ATTRIBUTE = 'data-appearance-preference'
export const APPEARANCE_RESOLVED_ATTRIBUTE = 'data-appearance-mode'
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

interface StoredAppearanceRecord {
  version?: number
  mode?: AppearanceMode
}

/**
 * Parse a versioned stored preference. Unknown versions, unknown modes and
 * malformed JSON are corrupt for this build and yield `null`; extra fields
 * are ignored so a later record (for example a palette field) can keep the
 * mode recorded here.
 */
export function parseStoredAppearancePreference(raw: string | null | undefined): AppearanceMode | null {
  if (!raw) return null
  try {
    // SAFETY: JSON.parse returns `any`. The decoder below only compares the two
    // named fields against the storage version and the known mode literals, so
    // arrays and primitives fail those comparisons; null payloads throw on
    // property access and are rejected by the enclosing catch.
    const record = JSON.parse(raw) as StoredAppearanceRecord
    if (record.version !== APPEARANCE_STORAGE_VERSION) return null
    return isAppearanceMode(record.mode) ? record.mode : null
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
export function readStoredAppearanceMode(
  storage: AppearanceStorage | undefined = defaultStorage(),
): AppearanceMode {
  if (!storage) return 'system'
  try {
    const stored = parseStoredAppearancePreference(storage.getItem(APPEARANCE_STORAGE_KEY))
    if (stored) return stored
    const legacy = storage.getItem(LEGACY_THEME_STORAGE_KEY)
    if (legacy !== null && LEGACY_DARK_THEME_IDS.has(legacy)) return 'dark'
  } catch {
    return 'system'
  }
  return 'system'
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
export function applyAppearanceMode(
  mode: AppearanceMode,
  prefersDark: boolean = systemPrefersDark(),
): ResolvedAppearanceMode {
  const resolved = resolveAppearanceMode(mode, prefersDark)
  if (typeof document !== 'undefined') {
    const root = document.documentElement
    root.setAttribute(APPEARANCE_PREFERENCE_ATTRIBUTE, mode)
    root.setAttribute(APPEARANCE_RESOLVED_ATTRIBUTE, resolved)
    root.style.colorScheme = resolved
  }
  return resolved
}

export function persistAppearanceMode(
  mode: AppearanceMode,
  storage: AppearanceStorage | undefined = defaultStorage(),
): boolean {
  if (!storage || !APPEARANCE_MODE_SET.has(mode)) return false
  try {
    storage.setItem(
      APPEARANCE_STORAGE_KEY,
      JSON.stringify({ version: APPEARANCE_STORAGE_VERSION, mode }),
    )
    return true
  } catch {
    return false
  }
}

export interface AppearanceSelection {
  mode: AppearanceMode
  resolved: ResolvedAppearanceMode
  persisted: boolean
}

/** Persist (best effort) and apply an explicit Settings choice immediately. */
export function selectAppearanceMode(
  mode: AppearanceMode,
  storage: AppearanceStorage | undefined = defaultStorage(),
): AppearanceSelection {
  const persisted = persistAppearanceMode(mode, storage)
  const resolved = applyAppearanceMode(mode)
  return { mode, resolved, persisted }
}

export interface AppliedAppearanceMode {
  preference: AppearanceMode | null
  resolved: ResolvedAppearanceMode | null
}

/** Read the currently applied attributes, tolerating absent or stale values. */
export function getAppliedAppearanceMode(): AppliedAppearanceMode {
  if (typeof document === 'undefined') return { preference: null, resolved: null }
  const preference = document.documentElement.getAttribute(APPEARANCE_PREFERENCE_ATTRIBUTE)
  const resolved = document.documentElement.getAttribute(APPEARANCE_RESOLVED_ATTRIBUTE)
  return {
    preference: isAppearanceMode(preference) ? preference : null,
    resolved: isResolvedAppearanceMode(resolved) ? resolved : null,
  }
}

/**
 * Apply the stored preference for this session and keep a System preference
 * following OS changes (explicit Light/Dark never move). Another tab's
 * choice is picked up through the storage event. Returns a cleanup function.
 */
export function initializeAppearance(
  storage: AppearanceStorage | undefined = defaultStorage(),
): () => void {
  if (typeof document === 'undefined') return () => undefined

  const mode = readStoredAppearanceMode(storage)
  applyAppearanceMode(mode)

  const cleanups: Array<() => void> = []

  if (typeof window !== 'undefined') {
    try {
      const query = window.matchMedia(SYSTEM_COLOR_SCHEME_QUERY)
      const onSystemChange = () => {
        const applied = getAppliedAppearanceMode().preference ?? mode
        if (applied === 'system') applyAppearanceMode('system', query.matches)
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
        applyAppearanceMode(readStoredAppearanceMode(storage))
      }
    }
    window.addEventListener('storage', onStorage)
    cleanups.push(() => window.removeEventListener('storage', onStorage))
  }

  return () => {
    for (const cleanup of cleanups) cleanup()
  }
}
