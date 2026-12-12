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
    expect(APPEARANCE_PALETTES).toEqual(['night-shift', 'newsprint'])
    expect(isAppearancePalette('night-shift')).toBe(true)
    expect(isAppearancePalette('newsprint')).toBe(true)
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
    ['missing mode', JSON.stringify({ version: 1, palette: 'newsprint' })],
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
      [APPEARANCE_STORAGE_KEY]: stored('light', { palette: 'newsprint' }),
      'comic-pile-theme': 'ink-gold',
    })
    expect(readStoredAppearancePreference(storage)).toEqual({
      mode: 'light',
      palette: 'newsprint',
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
    expect(applyAppearancePreference({ mode: 'light', palette: 'newsprint' }, true)).toBe('light')
    expect(document.documentElement.getAttribute('data-appearance-preference')).toBe('light')
    expect(document.documentElement.getAttribute('data-appearance-mode')).toBe('light')
    expect(document.documentElement.getAttribute(APPEARANCE_PALETTE_ATTRIBUTE)).toBe('newsprint')
    expect(document.documentElement.style.colorScheme).toBe('light')
    expect(getAppliedAppearance()).toEqual({
      preference: 'light',
      palette: 'newsprint',
      resolved: 'light',
    })
  })

  it('persists the versioned record with both independent fields', () => {
    const storage = fakeStorage()
    expect(persistAppearancePreference({ mode: 'dark', palette: 'newsprint' }, storage)).toBe(true)
    expect(JSON.parse(storage.values.get(APPEARANCE_STORAGE_KEY) ?? '')).toEqual({
      version: 1,
      mode: 'dark',
      palette: 'newsprint',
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
    const selection = selectAppearancePreference({ mode: 'dark', palette: 'newsprint' }, storage)
    expect(selection).toMatchObject({
      preference: { mode: 'dark', palette: 'newsprint' },
      resolved: 'dark',
      persisted: false,
    })
    expect(document.documentElement.getAttribute('data-appearance-mode')).toBe('dark')
    expect(document.documentElement.getAttribute(APPEARANCE_PALETTE_ATTRIBUTE)).toBe('newsprint')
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
      [APPEARANCE_STORAGE_KEY]: stored('dark', { palette: 'newsprint' }),
    })
    const cleanup = initializeAppearance(storage)
    expect(document.documentElement.getAttribute('data-appearance-mode')).toBe('dark')
    expect(document.documentElement.getAttribute(APPEARANCE_PALETTE_ATTRIBUTE)).toBe('newsprint')

    system.setPrefersDark(true)
    expect(document.documentElement.getAttribute('data-appearance-mode')).toBe('dark')
    cleanup()
  })

  it('follows OS changes while System keeps the selected palette', () => {
    system = mockSystemColorScheme(false)
    const cleanup = initializeAppearance(
      fakeStorage({ [APPEARANCE_STORAGE_KEY]: stored('system', { palette: 'newsprint' }) }),
    )
    expect(getAppliedAppearance()).toEqual({
      preference: 'system',
      palette: 'newsprint',
      resolved: 'light',
    })

    system.setPrefersDark(true)
    expect(document.documentElement.getAttribute('data-appearance-mode')).toBe('dark')
    expect(document.documentElement.getAttribute(APPEARANCE_PALETTE_ATTRIBUTE)).toBe('newsprint')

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

    storage.values.set(APPEARANCE_STORAGE_KEY, stored('dark', { palette: 'newsprint' }))
    window.dispatchEvent(new StorageEvent('storage', { key: APPEARANCE_STORAGE_KEY }))
    expect(getAppliedAppearance()).toEqual({
      preference: 'dark',
      palette: 'newsprint',
      resolved: 'dark',
    })
    cleanup()
  })
})

describe('custom palette variants (#6642)', () => {
  const dark = { paper: '#182521', ink: '#f1f5ea', action: '#e9c77e', order: '#d5c5f3' }
  const light = { paper: '#faf3e6', ink: '#2b282c', action: '#a3234e', order: '#6a4ca0' }

  beforeEach(() => {
    localStorage.clear()
    document.documentElement.removeAttribute('data-appearance-preference')
    document.documentElement.removeAttribute('data-appearance-mode')
    document.documentElement.removeAttribute('data-appearance-palette')
    document.documentElement.removeAttribute('data-appearance-custom')
    document.documentElement.style.cssText = ''
  })

  it('parses and normalizes both variants from the versioned record', () => {
    expect(
      parseStoredAppearancePreference(
        JSON.stringify({ version: 1, mode: 'system', palette: 'newsprint', custom: { dark, light: { ...light, ink: '#ABC' } } }),
      ),
    ).toEqual({
      mode: 'system',
      palette: 'newsprint',
      custom: { dark, light: { ...light, ink: '#aabbcc' } },
    })
  })

  it('drops a malformed variant without discarding the record or the other variant', () => {
    const parsed = parseStoredAppearancePreference(
      JSON.stringify({ version: 1, mode: 'light', custom: { dark: { ...dark, ink: 42 }, light } }),
    )
    expect(parsed).toEqual({ mode: 'light', palette: 'night-shift', custom: { light } })
  })

  it('ignores custom payloads that are not an object of known variants', () => {
    for (const custom of ['dark', ['#182521'], { sepia: dark }, { dark: { paper: '#182521' } }]) {
      expect(
        parseStoredAppearancePreference(JSON.stringify({ version: 1, mode: 'dark', custom })),
      ).toEqual({ mode: 'dark', palette: 'night-shift' })
    }
  })

  it('persists custom variants only when present and round-trips them', () => {
    const plain = fakeStorage()
    expect(persistAppearancePreference({ mode: 'dark', palette: 'newsprint' }, plain)).toBe(true)
    expect(JSON.parse(plain.values.get(APPEARANCE_STORAGE_KEY) ?? '')).toEqual({
      version: 1,
      mode: 'dark',
      palette: 'newsprint',
    })

    const withCustom = fakeStorage()
    expect(persistAppearancePreference({ mode: 'system', palette: 'night-shift', custom: { dark, light } }, withCustom)).toBe(true)
    expect(readStoredAppearancePreference(withCustom)).toEqual({
      mode: 'system',
      palette: 'night-shift',
      custom: { dark, light },
    })
  })

  it('applies the custom variant matching the resolved mode and removes stale tokens', () => {
    applyAppearancePreference({ mode: 'system', palette: 'night-shift', custom: { dark, light } }, true)
    expect(document.documentElement.getAttribute('data-appearance-custom')).toBe('dark')
    expect(document.documentElement.style.getPropertyValue('--theme-bg-page')).toBe('#182521')

    // Resolving Light swaps to the Light variant, not a merge of both.
    applyAppearancePreference({ mode: 'system', palette: 'night-shift', custom: { dark, light } }, false)
    expect(document.documentElement.getAttribute('data-appearance-custom')).toBe('light')
    expect(document.documentElement.style.getPropertyValue('--theme-bg-page')).toBe('#faf3e6')

    // A preset-only preference clears every token the custom variant owned.
    applyAppearancePreference({ mode: 'light', palette: 'night-shift' }, false)
    expect(document.documentElement.hasAttribute('data-appearance-custom')).toBe(false)
    expect(document.documentElement.style.getPropertyValue('--theme-bg-page')).toBe('')
    expect(document.documentElement.style.getPropertyValue('--theme-focus-ring')).toBe('')
  })

  it('keeps the matching custom variant when System follows the OS', () => {
    const system = mockSystemColorScheme(false)
    try {
      const cleanup = initializeAppearance(
        fakeStorage({
          [APPEARANCE_STORAGE_KEY]: JSON.stringify({ version: 1, mode: 'system', custom: { dark, light } }),
        }),
      )
      expect(document.documentElement.getAttribute('data-appearance-custom')).toBe('light')
      system.setPrefersDark(true)
      expect(document.documentElement.getAttribute('data-appearance-mode')).toBe('dark')
      expect(document.documentElement.getAttribute('data-appearance-custom')).toBe('dark')
      expect(document.documentElement.style.getPropertyValue('--theme-bg-page')).toBe('#182521')
      cleanup()
    } finally {
      system.restore()
    }
  })
})
