/**
 * Appearance mode contract (#6639): versioned per-browser System/Light/Dark
 * resolution, corrupt/unavailable storage fallbacks, and live OS following.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import {
  APPEARANCE_STORAGE_KEY,
  applyAppearanceMode,
  getAppliedAppearanceMode,
  initializeAppearance,
  isAppearanceMode,
  parseStoredAppearancePreference,
  persistAppearanceMode,
  readStoredAppearanceMode,
  resolveAppearanceMode,
  selectAppearanceMode,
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

function stored(mode: string, extra: Record<string, unknown> = {}): string {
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
      else delete cast<Record<string, unknown>>(window).matchMedia
    },
  }
}

describe('parseStoredAppearancePreference', () => {
  it.each(['system', 'light', 'dark'] as const)('accepts a versioned %s record', (mode) => {
    expect(parseStoredAppearancePreference(stored(mode))).toBe(mode)
  })

  it('ignores extra fields so a later record keeps its mode', () => {
    expect(parseStoredAppearancePreference(stored('dark', { palette: 'future-preset' }))).toBe('dark')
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
    ['missing mode', JSON.stringify({ version: 1 })],
  ])('rejects %s records', (_label, raw) => {
    expect(parseStoredAppearancePreference(raw as string | null)).toBeNull()
  })

  it('validates modes through isAppearanceMode', () => {
    expect(isAppearanceMode('system')).toBe(true)
    expect(isAppearanceMode('Dark')).toBe(false)
    expect(isAppearanceMode(null)).toBe(false)
  })
})

describe('readStoredAppearanceMode', () => {
  it('prefers a valid versioned record over a legacy dark choice', () => {
    const storage = fakeStorage({
      [APPEARANCE_STORAGE_KEY]: stored('light'),
      'comic-pile-theme': 'ink-gold',
    })
    expect(readStoredAppearanceMode(storage)).toBe('light')
  })

  it.each(['classic', 'ink-gold', 'command-center'])('maps identified legacy choice %s to Dark', (legacy) => {
    expect(readStoredAppearanceMode(fakeStorage({ 'comic-pile-theme': legacy }))).toBe('dark')
  })

  it('falls back to System for fresh and existing unmarked browsers', () => {
    expect(readStoredAppearanceMode(fakeStorage())).toBe('system')
    expect(readStoredAppearanceMode(fakeStorage({ 'comic-pile-theme': 'sepia' }))).toBe('system')
  })

  it('falls through corrupt versioned records to a legacy dark choice', () => {
    const storage = fakeStorage({
      [APPEARANCE_STORAGE_KEY]: '{corrupt',
      'comic-pile-theme': 'classic',
    })
    expect(readStoredAppearanceMode(storage)).toBe('dark')
  })

  it('falls back to System when storage throws or is absent', () => {
    const throwing: AppearanceStorage = {
      getItem: () => {
        throw new Error('storage disabled')
      },
      setItem: () => undefined,
    }
    expect(readStoredAppearanceMode(throwing)).toBe('system')
    expect(readStoredAppearanceMode(undefined)).toBe('system')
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
    document.documentElement.style.colorScheme = ''
  })

  afterEach(() => {
    vi.restoreAllMocks()
  })

  it('applies preference, resolved mode and color-scheme to the root', () => {
    expect(applyAppearanceMode('light', true)).toBe('light')
    expect(document.documentElement.getAttribute('data-appearance-preference')).toBe('light')
    expect(document.documentElement.getAttribute('data-appearance-mode')).toBe('light')
    expect(document.documentElement.style.colorScheme).toBe('light')
    expect(getAppliedAppearanceMode()).toEqual({ preference: 'light', resolved: 'light' })
  })

  it('persists only the versioned record', () => {
    const storage = fakeStorage()
    expect(persistAppearanceMode('dark', storage)).toBe(true)
    expect(JSON.parse(storage.values.get(APPEARANCE_STORAGE_KEY) ?? '')).toEqual({ version: 1, mode: 'dark' })
    expect(storage.values.has('comic-pile-theme')).toBe(false)
  })

  it('refuses to persist unknown modes', () => {
    const storage = fakeStorage()
    expect(persistAppearanceMode(cast<never>('sepia'), storage)).toBe(false)
    expect(storage.values.size).toBe(0)
  })

  it('still applies a choice for the visit when saving fails', () => {
    const storage = fakeStorage()
    storage.setItem = () => {
      throw new Error('quota')
    }
    const selection = selectAppearanceMode('dark', storage)
    expect(selection).toMatchObject({ mode: 'dark', resolved: 'dark', persisted: false })
    expect(document.documentElement.getAttribute('data-appearance-mode')).toBe('dark')
  })
})

describe('initializeAppearance', () => {
  let system: SystemMock | undefined

  beforeEach(() => {
    localStorage.clear()
    document.documentElement.removeAttribute('data-appearance-preference')
    document.documentElement.removeAttribute('data-appearance-mode')
  })

  afterEach(() => {
    system?.restore()
    system = undefined
    vi.restoreAllMocks()
  })

  it('applies the stored explicit mode and ignores later OS changes', () => {
    system = mockSystemColorScheme(false)
    const storage = fakeStorage({ [APPEARANCE_STORAGE_KEY]: stored('dark') })
    const cleanup = initializeAppearance(storage)
    expect(document.documentElement.getAttribute('data-appearance-mode')).toBe('dark')

    system.setPrefersDark(true)
    expect(document.documentElement.getAttribute('data-appearance-mode')).toBe('dark')
    cleanup()
  })

  it('follows OS changes while the preference is System', () => {
    system = mockSystemColorScheme(false)
    const cleanup = initializeAppearance(fakeStorage())
    expect(getAppliedAppearanceMode()).toEqual({ preference: 'system', resolved: 'light' })

    system.setPrefersDark(true)
    expect(document.documentElement.getAttribute('data-appearance-mode')).toBe('dark')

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

  it('re-resolves when another tab changes the stored preference', () => {
    system = mockSystemColorScheme(false)
    const storage = fakeStorage()
    const cleanup = initializeAppearance(storage)
    expect(document.documentElement.getAttribute('data-appearance-mode')).toBe('light')

    storage.values.set(APPEARANCE_STORAGE_KEY, stored('dark'))
    window.dispatchEvent(new StorageEvent('storage', { key: APPEARANCE_STORAGE_KEY }))
    expect(getAppliedAppearanceMode()).toEqual({ preference: 'dark', resolved: 'dark' })
    cleanup()
  })
})
