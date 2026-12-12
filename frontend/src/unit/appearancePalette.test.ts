/**
 * Built-in palette contract (#6647): the default `night-shift` preset keeps
 * its existing Dark token set and paper Light foundation, and the second
 * reader-facing preset (Newsprint) defines every semantic role in both modes
 * with readable contrast while leaving die/cover pixels untouched.
 */
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { runInNewContext } from 'node:vm'
import { describe, expect, it } from 'vitest'

const styles = readFileSync(resolve(process.cwd(), 'src/styles.css'), 'utf8')
const paletteStyles = readFileSync(resolve(process.cwd(), 'src/appearance-palettes.css'), 'utf8')

function blockAfter(source: string, selector: string): string {
  const start = source.indexOf(selector)
  expect(start, `missing block ${selector}`).toBeGreaterThanOrEqual(0)
  const open = source.indexOf('{', start)
  const close = source.indexOf('\n}', open)
  expect(close, `unterminated block ${selector}`).toBeGreaterThan(open)
  return source.slice(open + 1, close)
}

function tokenMap(block: string): Map<string, string> {
  const map = new Map<string, string>()
  for (const match of block.matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g)) {
    map.set(match[1], match[2].trim())
  }
  return map
}

function tokenValue(tokens: Map<string, string>, name: string): string {
  const value = tokens.get(name)
  if (!value) throw new Error(`missing ${name}`)
  return value
}

function luminance(hex: string): number {
  const channels = [1, 3, 5].map((start) => parseInt(hex.slice(start, start + 2), 16) / 255)
  const linear = channels.map((channel) =>
    channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4,
  )
  return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2]
}

function contrast(first: string, second: string): number {
  const [hi, lo] = [luminance(first), luminance(second)].sort((a, b) => b - a)
  return (hi + 0.05) / (lo + 0.05)
}

const defaultTokens = tokenMap(blockAfter(styles, ':root {'))
const darkTokens = tokenMap(blockAfter(paletteStyles, ":root[data-appearance-palette='newsprint'] {"))
const lightTokens = tokenMap(
  blockAfter(
    paletteStyles,
    ":root[data-appearance-palette='newsprint'][data-appearance-mode='light'] {",
  ),
)

const SURFACES = ['--theme-bg-page', '--theme-bg-nav', '--theme-bg-panel', '--theme-bg-hover'] as const
const TEXT_ROLES = [
  '--theme-text-primary',
  '--theme-text-muted',
  '--theme-text-dim',
  '--theme-comic-accent',
  '--theme-continuity-accent',
  '--theme-personal-accent',
  '--theme-warning',
  '--theme-success',
  '--theme-error',
  '--theme-danger',
] as const

describe('Newsprint built-in preset (#6647)', () => {
  it.each([
    ['Dark', darkTokens],
    ['Light', lightTokens],
  ] as const)('defines every semantic role in %s mode', (_mode, tokens) => {
    const expected = [...defaultTokens.keys()]
      .filter((token) => token.startsWith('--theme-') && token !== '--theme-text')
      .sort()
    expect([...tokens.keys()].filter((token) => token.startsWith('--theme-')).sort()).toEqual(expected)
    expect(blockAfter(
      paletteStyles,
      _mode === 'Light'
        ? ":root[data-appearance-palette='newsprint'][data-appearance-mode='light'] {"
        : ":root[data-appearance-palette='newsprint'] {",
    )).toContain(`color-scheme: ${_mode.toLowerCase()}`)
  })

  it('is a distinct preset from the unchanged default palette', () => {
    for (const role of ['--theme-bg-page', '--theme-bg-panel', '--theme-text-primary', '--theme-comic-accent']) {
      expect(darkTokens.get(role)?.toLowerCase(), role).not.toBe(defaultTokens.get(role)?.toLowerCase())
    }
    expect(defaultTokens.get('--theme-bg-page')).toBe('#14171d')
    expect(darkTokens.get('--theme-bg-page')).toBe('#1c1a17')
  })

  it.each([
    ['Dark', darkTokens],
    ['Light', lightTokens],
  ] as const)('keeps %s text and status roles at WCAG AA on every surface', (_mode, tokens) => {
    for (const role of TEXT_ROLES) {
      const color = tokenValue(tokens, role)
      for (const surface of SURFACES) {
        const ratio = contrast(color, tokenValue(tokens, surface))
        expect(ratio, `${role} on ${surface} is ${ratio.toFixed(2)}:1`).toBeGreaterThanOrEqual(4.5)
      }
    }
  })

  it.each([
    ['Dark', darkTokens],
    ['Light', lightTokens],
  ] as const)('keeps %s action foreground and focus ring readable', (_mode, tokens) => {
    const foreground = tokenValue(tokens, '--theme-primary-action-text')
    for (const surface of [
      '--theme-primary-action',
      '--theme-primary-action-hover',
      '--theme-continuity-accent',
      '--theme-danger',
      '--theme-danger-hover',
    ] as const) {
      expect(contrast(foreground, tokenValue(tokens, surface)), surface).toBeGreaterThanOrEqual(4.5)
    }
    const focus = tokenValue(tokens, '--theme-focus-ring')
    for (const surface of SURFACES) {
      expect(contrast(focus, tokenValue(tokens, surface)), surface).toBeGreaterThanOrEqual(3)
    }
  })

  it('does not change die or cover colors with the palette', () => {
    for (const tokens of [darkTokens, lightTokens]) {
      for (const dieRole of ['--die-light', '--die-dark', '--die-edge']) {
        expect(tokens.has(dieRole), `${dieRole} must not change with the palette`).toBe(false)
      }
    }
    expect(defaultTokens.get('--die-light')).toBe('#c2e9f1')
  })
})

describe('appearance boot palette resolution (#6647)', () => {
  const boot = readFileSync(resolve(process.cwd(), 'public/appearance-boot.js'), 'utf8')

  function runBoot(storage: Map<string, string>, prefersDark = false) {
    const attributes = new Map<string, string>()
    const style = { colorScheme: '' }
    const sandbox = {
      window: {
        localStorage: {
          getItem: (key: string) => storage.get(key) ?? null,
        },
        matchMedia: () => ({ matches: prefersDark }),
      },
      document: {
        documentElement: {
          setAttribute: (name: string, value: string) => {
            attributes.set(name, value)
          },
          style,
        },
      },
    }
    runInNewContext(boot, sandbox)
    return attributes
  }

  it('keeps a mode-only record and resolves the stable default palette', () => {
    const attributes = runBoot(
      new Map([['comic-pile-appearance:v1', JSON.stringify({ version: 1, mode: 'dark' })]]),
    )
    expect(attributes.get('data-appearance-mode')).toBe('dark')
    expect(attributes.get('data-appearance-palette')).toBe('night-shift')
  })

  it('keeps the mode for an unknown palette ID and falls back safely', () => {
    const attributes = runBoot(
      new Map([
        ['comic-pile-appearance:v1', JSON.stringify({ version: 1, mode: 'light', palette: 'neon' })],
      ]),
    )
    expect(attributes.get('data-appearance-mode')).toBe('light')
    expect(attributes.get('data-appearance-palette')).toBe('night-shift')
  })

  it('applies a stored Monokai Pro palette before first paint', () => {
    const attributes = runBoot(
      new Map([
        ['comic-pile-appearance:v1', JSON.stringify({ version: 1, mode: 'system', palette: 'monokai-pro' })],
      ]),
      true,
    )
    expect(attributes.get('data-appearance-mode')).toBe('dark')
    expect(attributes.get('data-appearance-palette')).toBe('monokai-pro')
  })

  it('uses the default palette for legacy and corrupt records', () => {
    expect(runBoot(new Map([['comic-pile-theme', 'classic']])).get('data-appearance-palette')).toBe(
      'night-shift',
    )
    const corrupt = runBoot(new Map([['comic-pile-appearance:v1', '{broken']]))
    expect(corrupt.get('data-appearance-preference')).toBe('system')
    expect(corrupt.get('data-appearance-palette')).toBe('night-shift')
  })
})
