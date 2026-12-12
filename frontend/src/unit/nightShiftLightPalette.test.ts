/**
 * Light default-preset token contract (#6639, paper foundation from #6647),
 * split from nightShiftPalette.test.ts for the file-size ratchet. Dark exact
 * colors and the boot contract stay there; Light contrast lives in
 * nightShiftContrast.test.ts. Here: the resolved paper-and-ink Light values,
 * role parity with Dark, and die-pixel preservation across modes.
 */
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { describe, expect, it } from 'vitest'

const styles = readFileSync(resolve(process.cwd(), 'src/styles.css'), 'utf8')

function blockAfter(selector: string): string {
  const start = styles.indexOf(selector)
  expect(start, `missing block ${selector}`).toBeGreaterThanOrEqual(0)
  const open = styles.indexOf('{', start)
  const close = styles.indexOf('\n}', open)
  expect(close, `unterminated block ${selector}`).toBeGreaterThan(open)
  return styles.slice(open + 1, close)
}

function tokenMap(block: string): Map<string, string> {
  const map = new Map<string, string>()
  for (const match of block.matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g)) {
    map.set(match[1], match[2].trim())
  }
  return map
}

const darkTokens = tokenMap(blockAfter(':root {'))
const lightTokens = tokenMap(blockAfter(":root[data-appearance-mode='light'] {"))

describe('Light Night Shift palette (#6639)', () => {
  it('uses the owner-reference Light colors for the canonical roles', () => {
    const expected = {
      '--theme-bg-page': '#faf3e6',
      '--theme-bg-nav': '#f0e7d6',
      '--theme-bg-panel': '#fffbf3',
      '--theme-bg-hover': '#eadfcb',
      '--theme-text-primary': '#2b282c',
      '--theme-text-muted': '#5c574e',
      '--theme-text-dim': '#655f54',
      '--theme-comic-accent': '#0a6b77',
      '--theme-continuity-accent': '#6a4ca0',
      '--theme-personal-accent': '#b02a52',
      '--theme-primary-action': '#a3234e',
      '--theme-primary-action-hover': '#861b3f',
      '--theme-primary-action-text': '#ffffff',
      '--theme-danger': '#a3232e',
      '--theme-danger-hover': '#871c25',
      '--theme-focus-ring': '#a3234e',
      '--theme-warning': '#7a4d00',
      '--theme-success': '#2e6b1f',
      '--theme-error': '#a3232e',
      '--theme-border': '#c8b99e',
    } satisfies Record<string, string>
    for (const [token, value] of Object.entries(expected)) {
      expect(lightTokens.get(token)?.toLowerCase(), token).toBe(value)
    }
  })

  it('redefines the same roles as Dark, with light color-scheme', () => {
    // The --theme-text alias stays inherited from :root because it resolves
    // through --theme-text-primary, which Light does redefine.
    const darkRoles = [...darkTokens.keys()]
      .filter((token) => token.startsWith('--theme-') && token !== '--theme-text')
      .sort()
    expect([...lightTokens.keys()].sort()).toEqual(darkRoles)
    expect(blockAfter(":root[data-appearance-mode='light'] {")).toContain('color-scheme: light')
    expect(blockAfter(':root {')).toContain('color-scheme: dark')
  })

  it('keeps die pixels identical across modes by not redefining die roles in Light', () => {
    for (const dieRole of ['--die-light', '--die-dark', '--die-edge']) {
      expect(lightTokens.has(dieRole), `${dieRole} must not change with mode`).toBe(false)
    }
    expect(darkTokens.get('--die-light')?.toLowerCase()).toBe('#c2e9f1')
    expect(darkTokens.get('--die-dark')?.toLowerCase()).toBe('#658e97')
    expect(darkTokens.get('--die-edge')?.toLowerCase()).toBe('#161c24')
  })
})
