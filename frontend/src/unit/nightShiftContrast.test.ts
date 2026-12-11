/**
 * WCAG contrast guard for the Night Shift token set (#6366 pattern 16, plus
 * the DependencyFlowchart lock check). Parses the single `:root` token set in
 * styles.css and asserts text roles keep >= 4.5:1 on every surface role, as
 * docs/FRONTEND_VISUAL_GRAMMAR.md requires. Also asserts the flowchart's
 * blocked-node lock (stroke: currentColor with color: var(--theme-warning))
 * stays visible (>= 3:1 for graphics) against the blocked node fill, which is
 * color-mix(danger 30%, transparent) over the page background.
 */
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { describe, expect, it } from 'vitest'

const CSS = readFileSync(resolve(__dirname, '../styles.css'), 'utf8')

const LIGHT_START = CSS.indexOf(":root[data-appearance-mode='light'] {")
if (LIGHT_START < 0) throw new Error('Light Night Shift block missing in styles.css')
const LIGHT_OPEN = CSS.indexOf('{', LIGHT_START)
const LIGHT_CLOSE = CSS.indexOf('\n}', LIGHT_OPEN)
if (LIGHT_CLOSE <= LIGHT_OPEN) throw new Error('unterminated Light Night Shift block')
const LIGHT_CSS = CSS.slice(LIGHT_OPEN + 1, LIGHT_CLOSE)

function token(name: string): string {
  const match = CSS.match(new RegExp(`${name}\\s*:\\s*(#[0-9a-fA-F]{6})\\b`))
  if (!match) throw new Error(`missing ${name} hex token in styles.css`)
  return match[1]
}

function lightToken(name: string): string {
  const match = LIGHT_CSS.match(new RegExp(`${name}\\s*:\\s*(#[0-9a-fA-F]{6})\\b`))
  if (!match) throw new Error(`missing Light ${name} hex token in styles.css`)
  return match[1]
}

function channel(hex: string, start: number): number {
  return parseInt(hex.slice(start, start + 2), 16) / 255
}

function luminance(hex: string): number {
  const linear = (c: number) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4)
  return (
    0.2126 * linear(channel(hex, 1)) +
    0.7152 * linear(channel(hex, 3)) +
    0.0722 * linear(channel(hex, 5))
  )
}

function contrast(foreground: string, background: string): number {
  const [hi, lo] = [luminance(foreground), luminance(background)].sort((a, b) => b - a)
  return (hi + 0.05) / (lo + 0.05)
}

/** Emulates `color-mix(in srgb, a P%, transparent)` over a base color. */
function mixOver(accent: string, percent: number, base: string): string {
  const blend = (a: string, b: string, start: number) =>
    Math.round((percent / 100) * parseInt(a.slice(start, start + 2), 16) + (1 - percent / 100) * parseInt(b.slice(start, start + 2), 16))
  return `#${[1, 3, 5].map((s) => blend(accent, base, s).toString(16).padStart(2, '0')).join('')}`
}

const SURFACES = ['--theme-bg-page', '--theme-bg-nav', '--theme-bg-panel', '--theme-bg-hover'] as const
const TEXT_ROLES = ['--theme-text-primary', '--theme-text-muted', '--theme-text-dim'] as const

describe('Night Shift text contrast (#6366 pattern 16)', () => {
  it.each(TEXT_ROLES)('%s keeps >= 4.5:1 on every surface role', (role) => {
    const fg = token(role)
    for (const surface of SURFACES) {
      const ratio = contrast(fg, token(surface))
      expect(
        ratio,
        `${role} (${fg}) on ${surface} (${token(surface)}) is ${ratio.toFixed(2)}:1, below 4.5:1`,
      ).toBeGreaterThanOrEqual(4.5)
    }
  })

  it('primary action foreground keeps >= 4.5:1 on action and hover', () => {
    const fg = token('--theme-primary-action-text')
    for (const surface of ['--theme-primary-action', '--theme-primary-action-hover'] as const) {
      const ratio = contrast(fg, token(surface))
      expect(ratio, `${surface} contrast ${ratio.toFixed(2)}:1`).toBeGreaterThanOrEqual(4.5)
    }
  })

  it('focus ring stays visible (>= 3:1) on the page surface', () => {
    expect(contrast(token('--theme-focus-ring'), token('--theme-bg-page'))).toBeGreaterThanOrEqual(3)
  })

  it('DependencyFlowchart blocked-node lock stays visible on Night Shift', () => {
    // Blocked thread nodes fill with color-mix(danger 30%, transparent) over the
    // page background; the lock icon strokes currentColor = --theme-warning.
    const blockedFill = mixOver(token('--theme-danger'), 30, token('--theme-bg-page'))
    const ratio = contrast(token('--theme-warning'), blockedFill)
    expect(
      ratio,
      `lock color --theme-warning on blocked node fill ${blockedFill} is ${ratio.toFixed(2)}:1, below 3:1`,
    ).toBeGreaterThanOrEqual(3)
  })
})

describe('Light Night Shift contrast (#6639)', () => {
  it.each(TEXT_ROLES)('%s keeps >= 4.5:1 on every Light surface role', (role) => {
    const fg = lightToken(role)
    for (const surface of SURFACES) {
      const ratio = contrast(fg, lightToken(surface))
      expect(
        ratio,
        `${role} (${fg}) on Light ${surface} (${lightToken(surface)}) is ${ratio.toFixed(2)}:1, below 4.5:1`,
      ).toBeGreaterThanOrEqual(4.5)
    }
  })

  it('Light accents and status roles keep >= 4.5:1 on every Light surface', () => {
    const roles = [
      '--theme-comic-accent',
      '--theme-continuity-accent',
      '--theme-personal-accent',
      '--theme-warning',
      '--theme-success',
      '--theme-error',
      '--theme-danger',
    ] as const
    for (const role of roles) {
      for (const surface of SURFACES) {
        const ratio = contrast(lightToken(role), lightToken(surface))
        expect(ratio, `${role} on Light ${surface} is ${ratio.toFixed(2)}:1`).toBeGreaterThanOrEqual(4.5)
      }
    }
  })

  it('Light primary action foreground keeps >= 4.5:1 on action surfaces', () => {
    const fg = lightToken('--theme-primary-action-text')
    for (const surface of [
      '--theme-primary-action',
      '--theme-primary-action-hover',
      '--theme-continuity-accent',
      '--theme-danger',
      '--theme-danger-hover',
    ] as const) {
      const ratio = contrast(fg, lightToken(surface))
      expect(ratio, `${surface} contrast ${ratio.toFixed(2)}:1`).toBeGreaterThanOrEqual(4.5)
    }
  })

  it('Light focus ring stays visible (>= 3:1) on every Light surface', () => {
    for (const surface of SURFACES) {
      expect(contrast(lightToken('--theme-focus-ring'), lightToken(surface))).toBeGreaterThanOrEqual(3)
    }
  })

  it('DependencyFlowchart blocked-node lock stays visible in Light mode', () => {
    const blockedFill = mixOver(lightToken('--theme-danger'), 30, lightToken('--theme-bg-page'))
    const ratio = contrast(lightToken('--theme-warning'), blockedFill)
    expect(
      ratio,
      `lock color --theme-warning on Light blocked node fill ${blockedFill} is ${ratio.toFixed(2)}:1, below 3:1`,
    ).toBeGreaterThanOrEqual(3)
  })
})
