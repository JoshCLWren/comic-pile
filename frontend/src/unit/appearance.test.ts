/**
 * Appearance preference contract (#6639 mode, #6647 palette): versioned
 * per-browser System/Light/Dark plus an independent built-in palette,
 * corrupt/unavailable storage fallbacks, mode-only migration, and live OS
 * following that retains the selected palette.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import {
  APPEARANCE_PALETTES,
  APPEARANCE_PALETTE_ATTRIBUTE,
  APPEARANCE_STORAGE_KEY,
  DEFAULT_APPEARANCE_PALETTE,
  applyAppearancePreference,
  getAppliedAppearance,
  initializeAppearance,
  isAppearanceMode,
  isAppearancePalette,
  parseStoredAppearancePreference,
  persistAppearancePreference,
  readStoredAppearancePreference,
  resolveAppearanceMode,
  selectAppearancePreference,
  SYSTEM_COLOR_SCHEME_QUERY,
  type AppearanceStorage,
} from '../appearance'
import { cast } from '../utils/cast'

function fakeStorage(values: Record<string, string> = {}): AppearanceStorage & { values: Map<string, string> } {
  const map = new Map(Object.entries(values))
  return {
    values: map,
    getItem: (key) => map.get(key) ?? null,
    setItem: (key, value) => {
      map.set(key, value)
    },
  }
}

function stored(mode: string, extra: { palette?: string } = {}): string {
  return JSON.stringify({ version: 1, mode, ...extra })
}

interface SystemMock {
  setPrefersDark: (value: boolean) => void
  restore: () => void
}

function mockSystemColorScheme(initial: boolean): SystemMock {
  let matches = initial
  const listeners = new Set<(event: MediaQueryListEvent) => void>()
  const query = {
    media: SYSTEM_COLOR_SCHEME_QUERY,
    get matches() {
      return matches
    },
    addEventListener: (_type: string, listener: (event: MediaQueryListEvent) => void) => {
      listeners.add(listener)
    },
    removeEventListener: (_type: string, listener: (event: MediaQueryListEvent) => void) => {
      listeners.delete(listener)
    },
    addListener: (listener: (event: MediaQueryListEvent) => void) => {
      listeners.add(listener)
    },
    removeListener: (listener: (event: MediaQueryListEvent) => void) => {
      listeners.delete(listener)
    },
  }
  // jsdom in this suite has no window.matchMedia at all, so install and
  // remove a plain stub instead of spying on an existing function.
  const original = Object.getOwnPropertyDescriptor(window, 'matchMedia')
  Object.defineProperty(window, 'matchMedia', {
    configurable: true,
    writable: true,
    value: vi.fn(() => cast<MediaQueryList>(query)),
  })
  return {
    setPrefersDark: (value) => {
      matches = value
      for (const listener of listeners) listener(cast<MediaQueryListEvent>({ matches: value }))
    },
    restore: () => {
      if (original) Object.defineProperty(window, 'matchMedia', original)
      else Reflect.deleteProperty(window, 'matchMedia')
    },
  }
}

describe('built-in palette IDs', () => {
  it('keeps the existing default palette on its stable internal ID', () => {
    expect(DEFAULT_APPEARANCE_PALETTE).toBe('night-shift')
    expect(APPEARANCE_PALETTES).toEqual(['night-shift', 'monokai-pro'])
    expect(isAppearancePalette('night-shift')).toBe(true)
    expect(isAppearancePalette('monokai-pro')).toBe(true)
    expect(isAppearancePalette('Monokai Pro')).toBe(false)
    expect(isAppearancePalette(null)).toBe(false)
  })
})

describe('parseStoredAppearancePreference', () => {
  it.each(['system', 'light', 'dark'] as const)('accepts a versioned %s record', (mode) => {
    expect(parseStoredAppearancePreference(stored(mode))).toEqual({
      mode,
      palette: DEFAULT_APPEARANCE_PALETTE,
    })
  })

  it.each([...APPEARANCE_PALETTES])('keeps a stored %s palette', (palette) => {
    expect(parseStoredAppearancePreference(stored('dark', { palette }))).toEqual({
      mode: 'dark',
      palette,
    })
  })

  it('migrates a mode-only record to the stable default palette', () => {
    expect(parseStoredAppearancePreference(stored('light'))).toEqual({
      mode: 'light',
      palette: 'night-shift',
    })
  })

  it('keeps the mode but falls back for an unknown palette ID', () => {
    expect(parseStoredAppearancePreference(stored('dark', { palette: 'future-preset' }))).toEqual({
      mode: 'dark',
      palette: DEFAULT_APPEARANCE_PALETTE,
    })
  })

  it.each([
    ['null', null],
    ['empty', ''],
    ['malformed JSON', '{not-json'],
    ['bare mode string', '"dark"'],
    ['array', '["dark"]'],
    ['wrong version', JSON.stringify({ version: 2, mode: 'dark' })],
    ['string version', JSON.stringify({ version: '1', mode: 'dark' })],
    ['unknown mode', stored('sepia')],
    ['missing mode', JSON.stringify({ version: 1, palette: 'monokai-pro' })],
  ])('rejects %s records', (_label, raw) => {
    expect(parseStoredAppearancePreference(raw)).toBeNull()
  })

  it('validates modes through isAppearanceMode', () => {
    expect(isAppearanceMode('system')).toBe(true)
    expect(isAppearanceMode('Dark')).toBe(false)
    expect(isAppearanceMode(null)).toBe(false)
  })
})

describe('readStoredAppearancePreference', () => {
  it('prefers a valid versioned record over a legacy dark choice', () => {
    const storage = fakeStorage({
      [APPEARANCE_STORAGE_KEY]: stored('light', { palette: 'monokai-pro' }),
      'comic-pile-theme': 'ink-gold',
    })
    expect(readStoredAppearancePreference(storage)).toEqual({
      mode: 'light',
      palette: 'monokai-pro',
    })
  })

  it.each(['classic', 'ink-gold', 'command-center'])(
    'maps identified legacy choice %s to Dark with the default palette',
    (legacy) => {
      expect(readStoredAppearancePreference(fakeStorage({ 'comic-pile-theme': legacy }))).toEqual({
        mode: 'dark',
        palette: DEFAULT_APPEARANCE_PALETTE,
      })
    },
  )

  it('falls back to System with the default palette for fresh and unmarked browsers', () => {
    const fallback = { mode: 'system', palette: DEFAULT_APPEARANCE_PALETTE }
    expect(readStoredAppearancePreference(fakeStorage())).toEqual(fallback)
    expect(readStoredAppearancePreference(fakeStorage({ 'comic-pile-theme': 'sepia' }))).toEqual(fallback)
  })

  it('keeps a mode-only record without losing the stored mode', () => {
    expect(readStoredAppearancePreference(fakeStorage({ [APPEARANCE_STORAGE_KEY]: stored('dark') }))).toEqual({
      mode: 'dark',
      palette: DEFAULT_APPEARANCE_PALETTE,
    })
  })

  it('falls through corrupt versioned records to a legacy dark choice', () => {
    const storage = fakeStorage({
      [APPEARANCE_STORAGE_KEY]: '{corrupt',
      'comic-pile-theme': 'classic',
    })
    expect(readStoredAppearancePreference(storage)).toEqual({
      mode: 'dark',
      palette: DEFAULT_APPEARANCE_PALETTE,
    })
  })

  it('falls back to System when storage throws or is absent', () => {
    const fallback = { mode: 'system', palette: DEFAULT_APPEARANCE_PALETTE }
    const throwing: AppearanceStorage = {
      getItem: () => {
        throw new Error('storage disabled')
      },
      setItem: () => undefined,
    }
    expect(readStoredAppearancePreference(throwing)).toEqual(fallback)
    expect(readStoredAppearancePreference(undefined)).toEqual(fallback)
  })
})

describe('resolveAppearanceMode', () => {
  it('lets System follow the OS and keeps explicit modes stable', () => {
    expect(resolveAppearanceMode('system', true)).toBe('dark')
    expect(resolveAppearanceMode('system', false)).toBe('light')
    expect(resolveAppearanceMode('light', true)).toBe('light')
    expect(resolveAppearanceMode('dark', false)).toBe('dark')
  })
})

describe('applying and persisting a choice', () => {
  beforeEach(() => {
    localStorage.clear()
    document.documentElement.removeAttribute('data-appearance-preference')
    document.documentElement.removeAttribute('data-appearance-mode')
    document.documentElement.removeAttribute(APPEARANCE_PALETTE_ATTRIBUTE)
    document.documentElement.style.colorScheme = ''
  })

  afterEach(() => {
    vi.restoreAllMocks()
  })

  it('applies preference, resolved mode, palette and color-scheme to the root', () => {
    expect(applyAppearancePreference({ mode: 'light', palette: 'monokai-pro' }, true)).toBe('light')
    expect(document.documentElement.getAttribute('data-appearance-preference')).toBe('light')
    expect(document.documentElement.getAttribute('data-appearance-mode')).toBe('light')
    expect(document.documentElement.getAttribute(APPEARANCE_PALETTE_ATTRIBUTE)).toBe('monokai-pro')
    expect(document.documentElement.style.colorScheme).toBe('light')
    expect(getAppliedAppearance()).toEqual({
      preference: 'light',
      palette: 'monokai-pro',
      resolved: 'light',
    })
  })

  it('persists the versioned record with both independent fields', () => {
    const storage = fakeStorage()
    expect(persistAppearancePreference({ mode: 'dark', palette: 'monokai-pro' }, storage)).toBe(true)
    expect(JSON.parse(storage.values.get(APPEARANCE_STORAGE_KEY) ?? '')).toEqual({
      version: 1,
      mode: 'dark',
      palette: 'monokai-pro',
    })
    expect(storage.values.has('comic-pile-theme')).toBe(false)
  })

  it('refuses to persist unknown modes or palettes', () => {
    const storage = fakeStorage()
    expect(persistAppearancePreference({ mode: cast<never>('sepia'), palette: 'night-shift' }, storage)).toBe(false)
    expect(persistAppearancePreference({ mode: 'dark', palette: cast<never>('neon') }, storage)).toBe(false)
    expect(storage.values.size).toBe(0)
  })

  it('still applies a choice for the visit when saving fails', () => {
    const storage = fakeStorage()
    storage.setItem = () => {
      throw new Error('quota')
    }
    const selection = selectAppearancePreference({ mode: 'dark', palette: 'monokai-pro' }, storage)
    expect(selection).toMatchObject({
      preference: { mode: 'dark', palette: 'monokai-pro' },
      resolved: 'dark',
      persisted: false,
    })
    expect(document.documentElement.getAttribute('data-appearance-mode')).toBe('dark')
    expect(document.documentElement.getAttribute(APPEARANCE_PALETTE_ATTRIBUTE)).toBe('monokai-pro')
  })
})

describe('initializeAppearance', () => {
  let system: SystemMock | undefined

  beforeEach(() => {
    localStorage.clear()
    document.documentElement.removeAttribute('data-appearance-preference')
    document.documentElement.removeAttribute('data-appearance-mode')
    document.documentElement.removeAttribute(APPEARANCE_PALETTE_ATTRIBUTE)
  })

  afterEach(() => {
    system?.restore()
    system = undefined
    vi.restoreAllMocks()
  })

  it('applies the stored explicit mode and palette and ignores later OS changes', () => {
    system = mockSystemColorScheme(false)
    const storage = fakeStorage({
      [APPEARANCE_STORAGE_KEY]: stored('dark', { palette: 'monokai-pro' }),
    })
    const cleanup = initializeAppearance(storage)
    expect(document.documentElement.getAttribute('data-appearance-mode')).toBe('dark')
    expect(document.documentElement.getAttribute(APPEARANCE_PALETTE_ATTRIBUTE)).toBe('monokai-pro')

    system.setPrefersDark(true)
    expect(document.documentElement.getAttribute('data-appearance-mode')).toBe('dark')
    cleanup()
  })

  it('follows OS changes while System keeps the selected palette', () => {
    system = mockSystemColorScheme(false)
    const cleanup = initializeAppearance(
      fakeStorage({ [APPEARANCE_STORAGE_KEY]: stored('system', { palette: 'monokai-pro' }) }),
    )
    expect(getAppliedAppearance()).toEqual({
      preference: 'system',
      palette: 'monokai-pro',
      resolved: 'light',
    })

    system.setPrefersDark(true)
    expect(document.documentElement.getAttribute('data-appearance-mode')).toBe('dark')
    expect(document.documentElement.getAttribute(APPEARANCE_PALETTE_ATTRIBUTE)).toBe('monokai-pro')

    system.setPrefersDark(false)
    expect(document.documentElement.getAttribute('data-appearance-mode')).toBe('light')
    cleanup()
  })

  it('stops following OS changes after cleanup', () => {
    system = mockSystemColorScheme(false)
    const cleanup = initializeAppearance(fakeStorage())
    cleanup()

    system.setPrefersDark(true)
    expect(document.documentElement.getAttribute('data-appearance-mode')).toBe('light')
  })

  it('re-resolves both fields when another tab changes the stored preference', () => {
    system = mockSystemColorScheme(false)
    const storage = fakeStorage()
    const cleanup = initializeAppearance(storage)
    expect(document.documentElement.getAttribute('data-appearance-mode')).toBe('light')

    storage.values.set(APPEARANCE_STORAGE_KEY, stored('dark', { palette: 'monokai-pro' }))
    window.dispatchEvent(new StorageEvent('storage', { key: APPEARANCE_STORAGE_KEY }))
    expect(getAppliedAppearance()).toEqual({
      preference: 'dark',
      palette: 'monokai-pro',
      resolved: 'dark',
    })
    cleanup()
  })
})
