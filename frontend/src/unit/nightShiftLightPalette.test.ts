/**
 * Light Night Shift token contract (#6639), split from
 * nightShiftPalette.test.ts for the file-size ratchet. Dark exact colors and
 * the boot contract stay there; Light contrast lives in
 * nightShiftContrast.test.ts. Here: the owner-reference Light values, role
 * parity with Dark, and die-pixel preservation across modes.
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
      '--theme-bg-page': '#eaf3f3',
      '--theme-bg-nav': '#e0ecec',
      '--theme-bg-panel': '#f5fafa',
      '--theme-bg-hover': '#dde9e9',
      '--theme-text-primary': '#14272b',
      '--theme-text-muted': '#42575c',
      '--theme-text-dim': '#4a6066',
      '--theme-comic-accent': '#176775',
      '--theme-continuity-accent': '#5e487d',
      '--theme-personal-accent': '#8a2f5e',
      '--theme-primary-action': '#176775',
      '--theme-primary-action-hover': '#0e4a56',
      '--theme-primary-action-text': '#ffffff',
      '--theme-danger': '#a12727',
      '--theme-danger-hover': '#8c1f1f',
      '--theme-focus-ring': '#176775',
      '--theme-warning': '#7a4d00',
      '--theme-success': '#146c43',
      '--theme-error': '#b42318',
      '--theme-border': '#afc1c4',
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
