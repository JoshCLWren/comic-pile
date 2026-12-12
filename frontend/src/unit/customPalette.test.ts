/**
 * Custom palette contract (#6642): bounded hex parsing, semantic-role
 * derivation from four editable colors, contrast validation that names the
 * failing pair, preset seeds that match the shipped CSS, and pre-paint boot
 * parity with the TypeScript derivation.
 */
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { runInNewContext } from 'node:vm'
import { describe, expect, it } from 'vitest'
import {
  CUSTOM_PALETTE_ROLES,
  CUSTOM_PALETTE_ROLE_META,
  CUSTOM_PALETTE_TOKEN_NAMES,
  PRESET_BASE_COLORS,
  contrastRatio,
  deriveCustomPaletteTokens,
  isCustomPaletteColors,
  mixHexColors,
  normalizeCustomPaletteColors,
  parseHexColor,
  presetBaseColors,
  readableActionText,
  suggestReadableColor,
  validateCustomPalette,
  type CustomPaletteColors,
} from '../customPalette'

const ILLUSTRATIVE_DARK: CustomPaletteColors = {
  paper: '#182521',
  ink: '#F1F5EA',
  action: '#E9C77E',
  order: '#D5C5F3',
}

const styles = readFileSync(resolve(process.cwd(), 'src/styles.css'), 'utf8')
const paletteStyles = readFileSync(resolve(process.cwd(), 'src/appearance-palettes.css'), 'utf8')
const boot = readFileSync(resolve(process.cwd(), 'public/appearance-boot.js'), 'utf8')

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
  for (const match of block.matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g)) map.set(match[1], match[2].trim())
  return map
}

function runBoot(storage: Map<string, string>, prefersDark = false) {
  const attributes = new Map<string, string>()
  const tokens = new Map<string, string>()
  const sandbox = {
    window: {
      localStorage: { getItem: (key: string) => storage.get(key) ?? null },
      matchMedia: () => ({ matches: prefersDark }),
    },
    document: {
      documentElement: {
        setAttribute: (name: string, value: string) => attributes.set(name, value),
        style: {
          colorScheme: '',
          setProperty: (name: string, value: string) => tokens.set(name, value),
        },
      },
    },
  }
  runInNewContext(boot, sandbox)
  return { attributes, tokens }
}

describe('custom palette hex parsing', () => {
  it('normalizes 3- and 6-digit hex colors to lowercase', () => {
    expect(parseHexColor('#ABC')).toBe('#aabbcc')
    expect(parseHexColor('  #182521  ')).toBe('#182521')
    expect(parseHexColor('#F1F5EA')).toBe('#f1f5ea')
  })

  it.each(['', '182521', '#12345', '#gggggg', 'rgb(1,2,3)'])('rejects %s', (value) => {
    expect(parseHexColor(value)).toBeNull()
  })

  it('accepts only objects with all four valid roles', () => {
    expect(isCustomPaletteColors(ILLUSTRATIVE_DARK)).toBe(true)
    expect(isCustomPaletteColors({ ...ILLUSTRATIVE_DARK, ink: 'not-a-color' })).toBe(false)
    expect(isCustomPaletteColors({ paper: '#182521' })).toBe(false)
    expect(isCustomPaletteColors(['#182521'])).toBe(false)
    expect(isCustomPaletteColors(null)).toBe(false)
  })

  it('normalizes every role without inventing values', () => {
    expect(normalizeCustomPaletteColors({ paper: '#ABC', ink: '#F1F5EA', action: '#E9C77E', order: '#D5C5F3' })).toEqual({
      paper: '#aabbcc',
      ink: '#f1f5ea',
      action: '#e9c77e',
      order: '#d5c5f3',
    })
  })
})

describe('custom palette derivation', () => {
  const tokens = deriveCustomPaletteTokens(ILLUSTRATIVE_DARK)

  it('owns exactly the bounded semantic role set', () => {
    expect(Object.keys(tokens).sort()).toEqual([...CUSTOM_PALETTE_TOKEN_NAMES].sort())
    for (const token of ['--die-light', '--die-dark', '--die-edge', '--theme-danger', '--theme-warning', '--theme-success', '--theme-error']) {
      expect(tokens, `${token} must stay with the preset`).not.toHaveProperty(token)
    }
  })

  it('maps the four editable colors onto their primary roles', () => {
    expect(tokens['--theme-bg-page']).toBe('#182521')
    expect(tokens['--theme-text-primary']).toBe('#f1f5ea')
    expect(tokens['--theme-primary-action']).toBe('#e9c77e')
    expect(tokens['--theme-continuity-accent']).toBe('#d5c5f3')
    expect(tokens['--theme-focus-ring']).toBe('#e9c77e')
  })

  it('derives surfaces between paper and ink', () => {
    expect(tokens['--theme-bg-panel']).toBe(mixHexColors('#182521', '#f1f5ea', 0.1))
    expect(tokens['--theme-bg-hover']).toBe(mixHexColors('#182521', '#f1f5ea', 0.17))
    expect(tokens['--theme-border']).toBe(mixHexColors('#182521', '#f1f5ea', 0.3))
    expect(tokens['--theme-text-muted']).toBe(mixHexColors('#f1f5ea', '#182521', 0.28))
  })

  it('picks an action label readable on both action states', () => {
    expect(contrastRatio(tokens['--theme-primary-action-text'], tokens['--theme-primary-action'])).toBeGreaterThanOrEqual(4.5)
    expect(contrastRatio(tokens['--theme-primary-action-text'], tokens['--theme-primary-action-hover'])).toBeGreaterThanOrEqual(4.5)
    expect(readableActionText('#e9c77e', '#d8b56f')).toBe('#111111')
    expect(readableActionText('#101820', '#0d1319')).toBe('#ffffff')
  })

  it('interpolates endpoints exactly', () => {
    expect(mixHexColors('#000000', '#ffffff', 0)).toBe('#000000')
    expect(mixHexColors('#000000', '#ffffff', 1)).toBe('#ffffff')
    expect(mixHexColors('#000000', '#ffffff', 0.5)).toBe('#808080')
  })
})

describe('custom palette validation', () => {
  it('accepts the illustrative Dark variant after checking every pairing', () => {
    const result = validateCustomPalette(ILLUSTRATIVE_DARK, 'dark')
    expect(result.issues).toEqual([])
    expect(result.valid).toBe(true)
  })

  it('accepts the Dark variant for every shipped preset seed', () => {
    for (const palette of ['night-shift', 'newsprint'] as const) {
      for (const variant of ['dark', 'light'] as const) {
        const result = validateCustomPalette(presetBaseColors(palette, variant), variant)
        expect(result.issues, `${palette} ${variant}`).toEqual([])
      }
    }
  })

  it('reports each invalid color with a readable field label', () => {
    const result = validateCustomPalette({ ...ILLUSTRATIVE_DARK, ink: '#12' }, 'dark')
    expect(result.valid).toBe(false)
    expect(result.issues).toContainEqual(
      expect.objectContaining({
        id: 'invalid-ink',
        pair: CUSTOM_PALETTE_ROLE_META.ink.label,
        required: 0,
        suggestion: expect.stringContaining('hex color'),
      }),
    )
  })

  it('names an inaccessible text/background pair and suggests a fix', () => {
    const result = validateCustomPalette({ ...ILLUSTRATIVE_DARK, paper: '#777777', ink: '#888888' }, 'dark')
    expect(result.valid).toBe(false)
    const issue = result.issues.find((candidate) => candidate.id === 'ink-paper')
    expect(issue).toBeDefined()
    expect(issue?.pair).toBe('Ink / text on Paper / background')
    expect(issue?.required).toBe(4.5)
    expect(issue?.ratio).toBeLessThan(4.5)
    expect(issue?.suggestion).toMatch(/Try ink #[0-9a-f]{6}/)
  })

  it('names an inaccessible reading-order accent pair', () => {
    const result = validateCustomPalette({ ...ILLUSTRATIVE_DARK, order: '#22301f' }, 'dark')
    expect(result.valid).toBe(false)
    expect(result.issues.some((issue) => issue.id === 'order-paper')).toBe(true)
  })

  it('requires the variant polarity to match its name', () => {
    const result = validateCustomPalette(
      { paper: '#ffffff', ink: '#000000', action: '#3366cc', order: '#663399' },
      'dark',
    )
    expect(result.valid).toBe(false)
    expect(result.issues.some((issue) => issue.id === 'variant-polarity')).toBe(true)
  })

  it('suggests a color that meets the requested contrast', () => {
    const suggestion = suggestReadableColor('#888888', '#777777', 4.5)
    expect(contrastRatio(suggestion, '#777777')).toBeGreaterThanOrEqual(4.5)
    expect(suggestReadableColor('#f1f5ea', '#182521', 4.5)).toBe('#f1f5ea')
  })

  it('has a label and description for every editable role', () => {
    for (const role of CUSTOM_PALETTE_ROLES) {
      expect(CUSTOM_PALETTE_ROLE_META[role].label.length).toBeGreaterThan(0)
      expect(CUSTOM_PALETTE_ROLE_META[role].description.length).toBeGreaterThan(0)
    }
  })
})

describe('preset seeds match the shipped CSS', () => {
  const defaultDark = tokenMap(blockAfter(styles, ':root {'))
  const defaultLight = tokenMap(blockAfter(styles, ":root[data-appearance-mode='light'] {"))
  const newsprintDark = tokenMap(blockAfter(paletteStyles, ":root[data-appearance-palette='newsprint'] {"))
  const newsprintLight = tokenMap(
    blockAfter(paletteStyles, ":root[data-appearance-palette='newsprint'][data-appearance-mode='light'] {"),
  )

  it.each([
    ['night-shift', 'dark', defaultDark],
    ['night-shift', 'light', defaultLight],
    ['newsprint', 'dark', newsprintDark],
    ['newsprint', 'light', newsprintLight],
  ] as const)('%s %s seeds paper, ink, action and order from CSS', (palette, variant, tokens) => {
    expect(presetBaseColors(palette, variant)).toEqual({
      paper: tokens.get('--theme-bg-page'),
      ink: tokens.get('--theme-text-primary'),
      action: tokens.get('--theme-primary-action'),
      order: tokens.get('--theme-continuity-accent'),
    })
  })

  it('covers every shipped preset and both modes', () => {
    expect(Object.keys(PRESET_BASE_COLORS).sort()).toEqual(['newsprint', 'night-shift'])
    for (const preset of Object.values(PRESET_BASE_COLORS)) {
      expect(Object.keys(preset).sort()).toEqual(['dark', 'light'])
    }
  })
})

describe('pre-paint boot custom resolution (#6642)', () => {
  const record = (custom: unknown) =>
    JSON.stringify({ version: 1, mode: 'dark', palette: 'night-shift', custom })

  it('applies the same derived tokens as the TypeScript runtime', () => {
    const { attributes, tokens } = runBoot(new Map([['comic-pile-appearance:v1', record({ dark: ILLUSTRATIVE_DARK })]]))
    expect(attributes.get('data-appearance-mode')).toBe('dark')
    expect(attributes.get('data-appearance-custom')).toBe('dark')
    expect(Object.fromEntries(tokens)).toEqual(deriveCustomPaletteTokens(ILLUSTRATIVE_DARK))
  })

  it('applies the variant that matches the resolved mode', () => {
    const light = { paper: '#faf3e6', ink: '#2b282c', action: '#a3234e', order: '#6a4ca0' }
    const { attributes, tokens } = runBoot(
      new Map([['comic-pile-appearance:v1', record({ dark: ILLUSTRATIVE_DARK, light })]]),
      false,
    )
    expect(attributes.get('data-appearance-mode')).toBe('dark')
    expect(tokens.get('--theme-bg-page')).toBe('#182521')
  })

  it('drops only the malformed variant and keeps the mode and preset', () => {
    const { attributes, tokens } = runBoot(
      new Map([
        [
          'comic-pile-appearance:v1',
          record({ dark: { ...ILLUSTRATIVE_DARK, paper: 'nope' }, light: { paper: '#faf3e6', ink: '#2b282c', action: '#a3234e', order: '#6a4ca0' } }),
        ],
      ]),
    )
    expect(attributes.get('data-appearance-mode')).toBe('dark')
    expect(attributes.get('data-appearance-palette')).toBe('night-shift')
    expect(attributes.has('data-appearance-custom')).toBe(false)
    expect(tokens.size).toBe(0)
  })

  it('ignores custom data when the whole record is corrupt', () => {
    const { attributes, tokens } = runBoot(
      new Map([['comic-pile-appearance:v1', JSON.stringify({ version: 2, mode: 'dark', custom: { dark: ILLUSTRATIVE_DARK } })]]),
    )
    expect(attributes.get('data-appearance-preference')).toBe('system')
    expect(attributes.has('data-appearance-custom')).toBe(false)
    expect(tokens.size).toBe(0)
  })
})
