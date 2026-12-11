/**
 * Night Shift is the sole visual identity (#5980), resolved in an explicit
 * Light or Dark mode since #6639. These guards keep the one-palette contract
 * in both modes: exact approved Dark colors, exact owner-reference Light
 * colors, legacy aliases that follow the active mode, die pixels unchanged
 * across modes, and WCAG AA contrast for text and status roles.
 */
import { createHash } from 'node:crypto'
import { existsSync, readFileSync, readdirSync } from 'node:fs'
import { resolve } from 'node:path'
import { describe, expect, it } from 'vitest'

function readFrontendFile(relativePath: string): string {
  return readFileSync(resolve(process.cwd(), relativePath), 'utf8')
}

function readVisualGrammar(): string {
  let directory = process.cwd()
  for (let depth = 0; depth < 4; depth += 1) {
    const candidate = resolve(directory, 'docs', 'FRONTEND_VISUAL_GRAMMAR.md')
    if (existsSync(candidate)) return readFileSync(candidate, 'utf8')
    directory = resolve(directory, '..')
  }
  throw new Error('docs/FRONTEND_VISUAL_GRAMMAR.md was not found above the frontend package')
}

function rootBlock(css: string): string {
  const start = css.indexOf(':root {')
  expect(start, 'canonical :root token set missing').toBeGreaterThanOrEqual(0)
  const open = css.indexOf('{', start)
  const close = css.indexOf('\n}', open)
  expect(close, 'unterminated :root block').toBeGreaterThan(open)
  return css.slice(open + 1, close)
}

function lightBlock(css: string): string {
  const start = css.indexOf(":root[data-appearance-mode='light'] {")
  expect(start, 'Light Night Shift block missing').toBeGreaterThanOrEqual(0)
  const open = css.indexOf('{', start)
  const close = css.indexOf('\n}', open)
  expect(close, 'unterminated Light block').toBeGreaterThan(open)
  return css.slice(open + 1, close)
}

function tokenMap(block: string): Map<string, string> {
  const map = new Map<string, string>()
  for (const match of block.matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g)) {
    map.set(match[1], match[2].trim())
  }
  return map
}

function resolveToken(tokens: Map<string, string>, name: string): string {
  const value = tokens.get(name)
  expect(value, `missing ${name}`).toBeTruthy()
  const referenced = value?.match(/^var\((--[\w-]+)\)$/)?.[1]
  // SAFETY: a referenced token is resolved from the same complete :root map
  return referenced ? resolveToken(tokens, referenced) : (value as string)
}

function luminance(color: string): number {
  const hex = color.match(/^#([0-9a-f]{6})$/i)?.[1]
  if (!hex) throw new Error(`Expected six-digit hex, got ${color}`)
  const channels = [0, 2, 4].map((offset) => {
    const channel = parseInt(hex.slice(offset, offset + 2), 16) / 255
    return channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4
  })
  return 0.2126 * channels[0] + 0.7152 * channels[1] + 0.0722 * channels[2]
}

function contrastRatio(first: string, second: string): number {
  const light = Math.max(luminance(first), luminance(second))
  const dark = Math.min(luminance(first), luminance(second))
  return (light + 0.05) / (dark + 0.05)
}

function collectConsumedThemeTokens(): Set<string> {
  const tokens = new Set<string>()
  const visit = (directory: string): void => {
    for (const entry of readdirSync(directory, { withFileTypes: true })) {
      const path = resolve(directory, entry.name)
      if (entry.isDirectory()) {
        if (entry.name !== 'node_modules' && entry.name !== 'generated') visit(path)
        continue
      }
      if (!/\.(?:ts|tsx|css)$/.test(entry.name)) continue
      if (/\.(?:test|spec)\.(?:ts|tsx)$/.test(entry.name)) continue
      const source = readFileSync(path, 'utf8')
      for (const match of source.matchAll(/--theme-[a-z0-9]+(?:-[a-z0-9]+)*/g)) {
        tokens.add(match[0])
      }
    }
  }
  visit(resolve(process.cwd(), 'src'))
  return tokens
}

const styles = readFrontendFile('src/styles.css')
const tokens = tokenMap(rootBlock(styles))
const lightTokens = tokenMap(lightBlock(styles))

// Directional border sides (border-t-*, border-r-*, border-b-*, border-l-*, plus x/y)
// must be covered too: `border-t-amber-500` does not match a plain `border-<palette>` guard.
const retiredUtility = /(?:bg|text|border(?:-[trblxy])?|ring|from|to|via|placeholder|divide|outline|shadow|accent|caret|fill|stroke|ring-offset)-(?:slate|gray|zinc|neutral|stone|red|orange|amber|yellow|lime|green|emerald|teal|cyan|sky|blue|indigo|violet|purple|fuchsia|pink|rose)-\d+/

describe('Night Shift single-palette contract (#5980, modes #6639)', () => {
  it('uses the approved prototype colors for the canonical roles', () => {
    const expected = {
      '--theme-bg-page': '#14171d',
      '--theme-bg-nav': '#1b1f27',
      '--theme-bg-panel': '#222832',
      '--theme-bg-hover': '#2b3340',
      '--theme-text-primary': '#eef1f4',
      '--theme-text-muted': '#b2bdcb',
      '--theme-comic-accent': '#9cdbe9',
      '--theme-continuity-accent': '#c1a7f5',
      '--theme-border': '#363e4c',
      '--theme-primary-action-text': '#111111',
      '--die-light': '#c2e9f1',
      '--die-dark': '#658e97',
      '--die-edge': '#161c24',
    } satisfies Record<string, string>
    for (const [token, value] of Object.entries(expected)) {
      expect(resolveToken(tokens, token).toLowerCase(), token).toBe(value)
    }
  })

  it('uses the owner-reference Light colors for the same canonical roles', () => {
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
      expect(resolveToken(lightTokens, token).toLowerCase(), token).toBe(value)
    }
    // The Light block redefines the same roles only: no new role appears in
    // one mode and vanishes in the other. The --theme-text alias stays
    // inherited from :root because it resolves through --theme-text-primary,
    // which Light does redefine.
    const darkRoles = [...tokens.keys()]
      .filter((token) => token.startsWith('--theme-') && token !== '--theme-text')
      .sort()
    const lightRoles = [...lightTokens.keys()].sort()
    expect(lightRoles).toEqual(darkRoles)
  })

  it('keeps die pixels identical across modes by not redefining die roles in Light', () => {
    for (const dieRole of ['--die-light', '--die-dark', '--die-edge']) {
      expect(lightTokens.has(dieRole), `${dieRole} must not change with mode`).toBe(false)
    }
  })

  it('renders Light text and status colors at WCAG AA contrast on every light surface', () => {
    const surfaces = [
      resolveToken(lightTokens, '--theme-bg-page'),
      resolveToken(lightTokens, '--theme-bg-nav'),
      resolveToken(lightTokens, '--theme-bg-panel'),
      resolveToken(lightTokens, '--theme-bg-hover'),
    ]
    const textRoles = [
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
    ]
    for (const token of textRoles) {
      const color = resolveToken(lightTokens, token)
      for (const surface of surfaces) {
        expect(contrastRatio(color, surface), `${token} on ${surface}`).toBeGreaterThanOrEqual(4.5)
      }
    }
    const foreground = resolveToken(lightTokens, '--theme-primary-action-text')
    for (const token of [
      '--theme-primary-action',
      '--theme-primary-action-hover',
      '--theme-continuity-accent',
      '--theme-danger',
      '--theme-danger-hover',
    ]) {
      expect(contrastRatio(foreground, resolveToken(lightTokens, token)), token).toBeGreaterThanOrEqual(4.5)
    }
    for (const surface of surfaces) {
      expect(
        contrastRatio(resolveToken(lightTokens, '--theme-focus-ring'), surface),
        `focus ring on ${surface}`,
      ).toBeGreaterThanOrEqual(3)
    }
  })

  it('declares every consumed --theme-* role in the one canonical set', () => {
    const consumed = collectConsumedThemeTokens()
    expect(consumed.size).toBeGreaterThan(0)
    expect(consumed.has('--theme-bg-hover'), 'hover role must be consumed by source').toBe(true)
    for (const token of consumed) {
      expect(tokens.get(token), `${token} is consumed but not declared`).toBeTruthy()
    }
  })

  it('points legacy aliases at the canonical semantic roles', () => {
    const aliases = {
      '--bg-main': 'var(--theme-bg-page)',
      '--bg-darker': 'var(--theme-bg-panel)',
      '--text-primary': 'var(--theme-text-primary)',
      '--text-muted': 'var(--theme-text-muted)',
      '--text-dim': 'var(--theme-text-dim)',
      '--accent-primary': 'var(--theme-comic-accent)',
      '--accent-red': 'var(--theme-danger)',
      '--glass-bg': 'var(--theme-bg-panel)',
      '--glass-border': 'var(--theme-border)',
      '--theme-text': 'var(--theme-text-primary)',
    } satisfies Record<string, string>
    for (const [alias, target] of Object.entries(aliases)) {
      expect(tokens.get(alias), alias).toBe(target)
    }
  })

  it('keeps comic, continuity and personal accents distinct concrete colors', () => {
    const accents = ['--theme-comic-accent', '--theme-continuity-accent', '--theme-personal-accent']
      .map((token) => resolveToken(tokens, token).toLowerCase())
    expect(new Set(accents).size).toBe(accents.length)
    for (const accent of accents) {
      expect(accent).toMatch(/^#[0-9a-f]{6}$/)
    }
  })

  it('keeps status roles semantically separate from the primary action', () => {
    const primary = resolveToken(tokens, '--theme-primary-action').toLowerCase()
    for (const token of ['--theme-danger', '--theme-error', '--theme-warning', '--theme-success']) {
      expect(resolveToken(tokens, token).toLowerCase(), token).not.toBe(primary)
    }
    expect(resolveToken(tokens, '--theme-danger-hover')).not.toBe(
      resolveToken(tokens, '--theme-danger'),
    )
  })

  it('renders text and status colors at WCAG AA contrast on every shared surface', () => {
    const surfaces = [
      resolveToken(tokens, '--theme-bg-page'),
      resolveToken(tokens, '--theme-bg-nav'),
      resolveToken(tokens, '--theme-bg-panel'),
      resolveToken(tokens, '--theme-bg-hover'),
    ]
    const textRoles = [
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
    ]
    for (const token of textRoles) {
      const color = resolveToken(tokens, token)
      for (const surface of surfaces) {
        expect(contrastRatio(color, surface), `${token} on ${surface}`).toBeGreaterThanOrEqual(4.5)
      }
    }
  })

  it('keeps the primary-action foreground readable in both action states', () => {
    const foreground = resolveToken(tokens, '--theme-primary-action-text')
    for (const token of [
      '--theme-primary-action',
      '--theme-primary-action-hover',
      '--theme-continuity-accent',
      '--theme-danger',
      '--theme-danger-hover',
    ]) {
      expect(contrastRatio(foreground, resolveToken(tokens, token)), token).toBeGreaterThanOrEqual(4.5)
    }
  })

  it('keeps solid action controls on the dark high-contrast foreground', () => {
    const visit = (directory: string): string[] => {
      const files: string[] = []
      for (const entry of readdirSync(directory, { withFileTypes: true })) {
        const path = resolve(directory, entry.name)
        if (entry.isDirectory()) {
          if (entry.name !== 'generated' && entry.name !== 'types') files.push(...visit(path))
          continue
        }
        if (/\.(?:ts|tsx)$/.test(entry.name) && !/\.(?:test|spec)\./.test(entry.name)) files.push(path)
      }
      return files
    }
    for (const path of visit(resolve(process.cwd(), 'src'))) {
      for (const line of readFrontendFile(path).split('\n')) {
        if (/bg-\[var\(--theme-(?:primary-action|primary-action-hover|continuity-accent|danger)\)\](?!\/)/.test(line)) {
          expect(line, `${path} solid action must use primary-action foreground`).not.toMatch(
            /text-\[var\(--theme-text-primary\)\]|text-black/,
          )
        }
        expect(line).not.toContain(
          "backgroundColor: 'var(--theme-primary-action)', color: 'var(--theme-text-primary)'",
        )
      }
    }
  })

  it('documents every canonical role in the visual grammar', () => {
    const grammar = readVisualGrammar()
    for (const [token] of [...tokens, ...lightTokens]) {
      if (token.startsWith('--theme-')) {
        expect(grammar, `${token} must be documented`).toContain(token)
      }
    }
  })

  it('has no retired palette or data-theme switch; Light is the one appearance-mode block', () => {
    expect(styles).not.toMatch(/\[data-theme\s*=/)
    expect(styles.match(/:root\[data-appearance-mode='light'\] \{/g)).toHaveLength(1)
    expect(rootBlock(styles)).toContain('color-scheme: dark')
    expect(lightBlock(styles)).toContain('color-scheme: light')
    for (const retired of ['classic', 'ink-gold', 'command-center']) {
      expect(styles).not.toContain(retired)
    }
    for (const legacy of ['#1a1410', '#d4890e', '#e8d5b0', '#a0937e', '#c0392b', '#2a2018', '#110e0a']) {
      expect(styles.toLowerCase()).not.toContain(legacy)
    }
  })
})

describe('Night Shift boot and storage contract (#5980, modes #6639)', () => {
  const sourceRoot = resolve(process.cwd(), 'src')

  it('includes the exact owner-approved prototype artifact', () => {
    let directory = process.cwd()
    let prototypePath = ''
    for (let depth = 0; depth < 4; depth += 1) {
      const candidate = resolve(directory, 'docs', 'design', 'comicpile-night-shift.html')
      if (existsSync(candidate)) {
        prototypePath = candidate
        break
      }
      directory = resolve(directory, '..')
    }
    expect(prototypePath, 'approved Night Shift prototype must be in docs/design').not.toBe('')
    const content = readFileSync(prototypePath)
    const blobHash = createHash('sha1')
      .update(`blob ${content.length}\0`)
      .update(content)
      .digest('hex')
    expect(blobHash, 'prototype must match the owner-verified Git blob').toBe(
      '4e45352848f3eb53ebfe0e1eee5339868aaafe70',
    )
  })

  it('reads only the versioned appearance preference and legacy dark ids, never writing the retired theme key', () => {
    const visit = (directory: string): string[] => {
      const files: string[] = []
      for (const entry of readdirSync(directory, { withFileTypes: true })) {
        const path = resolve(directory, entry.name)
        if (entry.isDirectory()) {
          if (entry.name !== 'node_modules' && entry.name !== 'generated') files.push(...visit(path))
          continue
        }
        if (/\.(?:ts|tsx)$/.test(entry.name) && !/\.(?:test|spec)\./.test(entry.name)) {
          files.push(path)
        }
      }
      return files
    }
    for (const path of visit(sourceRoot)) {
      const source = readFileSync(path, 'utf8')
      expect(source, `${path} must not set data-theme`).not.toContain("setAttribute('data-theme'")
      expect(source, `${path} must not write the retired theme key`).not.toMatch(
        /setItem\(\s*['"]comic-pile-theme/,
      )
      expect(source, `${path} must not restore a retired palette id`).not.toMatch(
        /setAttribute\([^)]*(?:classic|ink-gold|command-center)/,
      )
    }
    const appearance = readFrontendFile('src/appearance.ts')
    expect(appearance).toContain("'comic-pile-appearance:v1'")
    expect(appearance).toContain('record.version !== APPEARANCE_STORAGE_VERSION')
    expect(appearance).toContain('LEGACY_THEME_STORAGE_KEY')
    const settings = readFrontendFile('src/pages/SettingsPage.tsx')
    expect(settings, 'Settings appearance is per-browser only').not.toContain('users/me/preferences')
    expect(settings, 'Settings appearance is per-browser only').not.toContain('preferencesApi')
  })

  it('keeps shared shell components on semantic tokens', () => {
    const sharedSurfaces = [
      'src/components/Tooltip.tsx',
      'src/components/LoadingSpinner.tsx',
      'src/components/Modal.tsx',
      'src/components/AppErrorBoundary.tsx',
      'src/components/Navigation.tsx',
      'src/contexts/ToastProvider.tsx',
      'src/pages/QueuePage/QueueControls.tsx',
    ]
    for (const file of sharedSurfaces) {
      const source = readFrontendFile(file)
      for (const legacy of ['#1a1410', '#d4890e', 'amber-', 'stone-', 'white/5', 'white/10']) {
        expect(source.toLowerCase(), `${file} still uses legacy palette ${legacy}`).not.toContain(
          legacy.toLowerCase(),
        )
      }
    }
  })

  it('consumes the navigation role in the shared shell', () => {
    const navigation = readFrontendFile('src/components/Navigation.tsx')
    expect(navigation).toContain(
      'border-r border-[var(--theme-border)] bg-[var(--theme-bg-nav)]',
    )
    expect(navigation).toContain(
      'bg-[var(--theme-bg-nav)] p-2 shadow-2xl md:bottom-24 md:right-6',
    )
    expect(styles).toContain('background: var(--theme-bg-nav);')
  })

  it('applies Night Shift colors in both modes in the inline bootstrap shell', () => {
    const shell = readFrontendFile('index.html')
    for (const color of [
      '#14171d',
      '#1b1f27',
      '#222832',
      '#eef1f4',
      '#b2bdcb',
      '#9cdbe9',
      '#363e4c',
      // Light resolved roles (#6639).
      '#eaf3f3',
      '#e0ecec',
      '#f5fafa',
      '#14272b',
      '#42575c',
      '#176775',
      '#afc1c4',
    ]) {
      expect(shell.toLowerCase(), `bootstrap shell needs ${color}`).toContain(color)
    }
    expect(shell.toLowerCase()).not.toContain('#20242d')
    expect(shell.toLowerCase()).not.toContain('#303644')
    expect(shell).not.toContain('#2b2118')
    expect(shell).not.toContain('#d4a35f')
    expect(shell).not.toContain("setAttribute('data-theme'")
    expect(shell).not.toMatch(/\[data-theme\s*=/)
    // Pre-paint resolution: read-only, guarded, and ahead of the shell style
    // and body so the first paint already carries the resolved mode.
    expect(shell).toContain("localStorage.getItem('comic-pile-appearance:v1')")
    expect(shell).toContain("localStorage.getItem('comic-pile-theme')")
    expect(shell).toContain("setAttribute('data-appearance-mode'")
    expect(shell).toContain("matchMedia('(prefers-color-scheme: dark)')")
    expect(shell).not.toContain('localStorage.setItem')
    const scriptIndex = shell.indexOf('comic-pile-appearance:v1')
    expect(scriptIndex).toBeGreaterThanOrEqual(0)
    expect(scriptIndex).toBeLessThan(shell.indexOf('<style>'))
    expect(scriptIndex).toBeLessThan(shell.indexOf('id="bootstrap-shell"'))
  })

  it('matches directional retired border utilities in the palette guard', () => {
    for (const utility of [
      'border-amber-500',
      'border-t-amber-500',
      'border-r-rose-400',
      'border-b-blue-600',
      'border-l-stone-200',
      'border-x-red-500',
      'border-y-emerald-500',
    ]) {
      expect(retiredUtility.test(utility), `${utility} must match the guard`).toBe(true)
    }
  })

  it('keeps every runtime surface off retired Tailwind palettes and raw theme literals', () => {
    const files: string[] = []
    const visit = (directory: string): void => {
      for (const entry of readdirSync(directory, { withFileTypes: true })) {
        const path = resolve(directory, entry.name)
        if (entry.isDirectory()) {
          if (entry.name !== 'generated' && entry.name !== 'types') visit(path)
          continue
        }
        if (/\.(?:ts|tsx|css)$/.test(entry.name) && !/\.(?:test|spec)\.(?:ts|tsx)$/.test(entry.name)) {
          files.push(path)
        }
      }
    }
    visit(sourceRoot)

    const retiredWhiteUtility = /(?:bg|text|border|ring|from|to|via)-(?:white)(?:\/|\[)/
    const retiredLiterals = [
      '#1a1410', '#d4890e', '#110e0a', '#2b2118', '#d4a35f', '#e8d5b0', '#a0937e', '#c0392b',
      '#20242d', '#303644', '#3b4352', '#4d5767',
      'rgba(6,182,212', 'rgba(6, 182, 212', 'rgba(168,85,247', 'rgba(168, 85, 247',
      'rgba(212,137,14', 'rgba(212, 137, 14', 'rgba(165,243,252', 'rgba(165, 243, 252',
      'rgb(165, 243, 252)', 'rgb(250, 204, 139)', 'rgba(250, 204, 139', 'rgba(255,255,255',
      'rgba(255, 255, 255',
    ]
    for (const path of files) {
      const source = readFileSync(path, 'utf8')
      expect(source, `${path} still uses a retired Tailwind palette`).not.toMatch(retiredUtility)
      expect(source, `${path} still uses a raw white palette utility`).not.toMatch(retiredWhiteUtility)
      for (const literal of retiredLiterals) {
        expect(source.toLowerCase(), `${path} still uses legacy literal ${literal}`).not.toContain(literal)
      }
    }
  })

  it('uses the approved Night Shift dice colors', () => {
    const config = readFrontendFile('src/components/diceRenderConfig.ts')
    expect(config).toContain(`textColor: '${resolveToken(tokens, '--theme-primary-action-text')}'`)
    expect(config).toContain(`borderColor: '${resolveToken(tokens, '--die-dark')}'`)
    expect(config).toContain(`backgroundColor: '${resolveToken(tokens, '--die-light')}'`)
    expect(config).toContain(`edgeColor: '${resolveToken(tokens, '--die-edge')}'`)
    expect(config).toContain(`NIGHT_SHIFT_DIE_COLOR = 0x${resolveToken(tokens, '--die-light').slice(1)}`)
    expect(config).toContain(`NIGHT_SHIFT_DIE_EDGE_COLOR = 0x${resolveToken(tokens, '--die-edge').slice(1)}`)
  })
})
