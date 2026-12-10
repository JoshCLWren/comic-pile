/**
 * Cross-view closure guard for #6366 (deslopify every view).
 *
 * The per-slice guards (`deslopifyPublicPages`, `sharedPrimitivesDeslopify`,
 * `creatorViewsDeslopify`, `RollSessionDeslopify`) each own one area. This guard
 * is the repo-wide backstop for the patterns that must never reappear anywhere
 * in `src/pages` or `src/components`:
 *
 * - #9 emoji as icons (Unicode-range sweep, never a hand-maintained list)
 * - #6 monospace labels, #3 italic accents
 * - #20 gradients, #14 glass cards, #21 decorative glow, #17 motion without a
 *   reduced-motion escape hatch
 * - #4 eyebrow treatment leaking into headings or form labels
 *
 * It also computes the two contrast checks the #6366 checklist calls out by
 * value instead of by eye: the `--theme-text-dim` body role and the
 * DependencyFlowchart lock on the Night Shift blocked-node fill.
 */
import { readFileSync, readdirSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { describe, expect, it } from 'vitest'

const SRC_DIRECTORY = resolve(__dirname, '..')
const FRONTEND_DIRECTORY = resolve(SRC_DIRECTORY, '..')

function sourceFiles(...directories: string[]): string[] {
  const files: string[] = []
  for (const directory of directories) {
    for (const entry of readdirSync(directory, { withFileTypes: true })) {
      const path = join(directory, entry.name)
      if (entry.isDirectory()) {
        files.push(...sourceFiles(path))
      } else if (/\.tsx?$/.test(entry.name) && !entry.name.endsWith('.d.ts')) {
        files.push(path)
      }
    }
  }
  return files
}

const SURFACE_FILES = sourceFiles(
  resolve(SRC_DIRECTORY, 'pages'),
  resolve(SRC_DIRECTORY, 'components'),
)

function relative(path: string): string {
  return path.slice(FRONTEND_DIRECTORY.length + 1)
}

/**
 * Every occurrence of `pattern` in the surface, reported as `file:line`.
 *
 * A source scan cannot judge intent, so it must be precise: the failure names
 * the exact hit so the author can either fix it or justify an allowlist entry.
 */
function find(pattern: RegExp): string[] {
  const hits: string[] = []
  for (const file of SURFACE_FILES) {
    const source = readFileSync(file, 'utf8')
    const lines = source.split('\n')
    lines.forEach((line, index) => {
      const match = line.match(pattern)
      if (match) hits.push(`${relative(file)}:${index + 1} ${JSON.stringify(match[0])}`)
    })
  }
  return hits
}

describe('deslopify all views (#6366)', () => {
  /**
   * `★` (U+2605) and `½` (U+00BD) are typographic rating glyphs, not emoji
   * presentation: they render as text, keep the reader's font, and carry the
   * rating value the product is built around. They are stripped before the
   * sweep so a future Unicode table change cannot turn a rating readout into a
   * false positive, while every real pictograph still fails.
   */
  it('keeps emoji out of every page, component and the first-paint shell', () => {
    const emoji = /[\p{Extended_Pictographic}\p{Emoji_Presentation}]/u
    const ratingGlyphs = /[★½]/g
    const hits: string[] = []
    for (const file of SURFACE_FILES) {
      const source = readFileSync(file, 'utf8').replace(ratingGlyphs, '')
      source.split('\n').forEach((line, index) => {
        const match = line.match(emoji)
        if (match) hits.push(`${relative(file)}:${index + 1} ${JSON.stringify(match[0])}`)
      })
    }
    const shell = readFileSync(resolve(FRONTEND_DIRECTORY, 'index.html'), 'utf8')
    const shellMatch = shell.replace(ratingGlyphs, '').match(emoji)
    if (shellMatch) hits.push(`index.html ${JSON.stringify(shellMatch[0])}`)
    expect(hits, 'emoji characters are not icons; use Heroicons or inline SVG').toEqual([])
  })

  it('keeps monospace and italic out of labels, controls and copy', () => {
    expect(find(/font-mono/), 'monospace is only for code and copyable values').toEqual([])
    expect(find(/(?<![\w-])italic(?![\w-])/), 'italic accent text is not a heading style').toEqual([])
  })

  it('keeps the retired slop surfaces out of the app', () => {
    expect(find(/bg-(?:gradient|linear|radial|conic)-/), 'gradients are retired').toEqual([])
    expect(find(/bg-clip-text|text-transparent/), 'gradient text is retired').toEqual([])
    expect(find(/glass-card/), 'glass-card is retired; use surface-panel').toEqual([])
    expect(find(/blur-3xl/), 'decorative glow orbs are retired').toEqual([])
    expect(find(/placehold\.co|via\.placeholder|Lorem ipsum/i), 'invented placeholders are not proof').toEqual([])
  })

  it('gives every loading animation a reduced-motion escape hatch', () => {
    const missing: string[] = []
    for (const file of SURFACE_FILES) {
      readFileSync(file, 'utf8').split('\n').forEach((line, index) => {
        if (!/animate-(?:spin|pulse|bounce|ping)\b/.test(line)) return
        if (line.includes('motion-reduce:animate-none')) return
        missing.push(`${relative(file)}:${index + 1}`)
      })
    }
    expect(missing, 'motion must respect prefers-reduced-motion').toEqual([])
  })

  it('keeps the eyebrow treatment out of headings and form labels', () => {
    // Eyebrows are allowed on real status/category badges. They are not allowed
    // on headings (section names are visible already) or form labels.
    const eyebrow = /uppercase/
    const wideTracking = /tracking-(?:wide|wider|widest|\[)/
    const violations: string[] = []
    for (const file of SURFACE_FILES) {
      const source = readFileSync(file, 'utf8')
      for (const match of source.matchAll(/<h[1-6]\b[\s\S]*?>/g)) {
        if (eyebrow.test(match[0]) && wideTracking.test(match[0])) {
          violations.push(`${relative(file)} heading ${JSON.stringify(match[0].slice(0, 80))}`)
        }
      }
      for (const match of source.matchAll(/<(?:label|legend)\b[\s\S]*?>/g)) {
        if (eyebrow.test(match[0])) {
          violations.push(`${relative(file)} label ${JSON.stringify(match[0].slice(0, 80))}`)
        }
      }
    }
    expect(violations).toEqual([])
  })
})

/** Read the Night Shift token set from the single palette source. */
function palette(): Map<string, string> {
  const css = readFileSync(resolve(SRC_DIRECTORY, 'styles.css'), 'utf8')
  const root = css.slice(css.indexOf(':root {'), css.indexOf('}', css.indexOf(':root {')))
  const tokens = new Map<string, string>()
  for (const match of root.matchAll(/(--theme-[\w-]+):\s*(#[0-9a-fA-F]{6})/g)) {
    tokens.set(match[1], match[2])
  }
  return tokens
}

/** Resolve a required token, failing the test with its name instead of undefined. */
function token(tokens: Map<string, string>, name: string): string {
  const value = tokens.get(name)
  if (value === undefined) throw new Error(`${name} must stay a resolved hex token`)
  return value
}

function channels(hex: string): [number, number, number] {
  const value = Number.parseInt(hex.slice(1), 16)
  return [(value >> 16) & 0xff, (value >> 8) & 0xff, value & 0xff]
}

function luminance(hex: string): number {
  const [red, green, blue] = channels(hex).map((channel) => {
    const unit = channel / 255
    return unit <= 0.04045 ? unit / 12.92 : ((unit + 0.055) / 1.055) ** 2.4
  })
  return 0.2126 * red + 0.7152 * green + 0.0722 * blue
}

function contrast(first: string, second: string): number {
  const [light, dark] = [luminance(first), luminance(second)].sort((a, b) => b - a)
  return (light + 0.05) / (dark + 0.05)
}

/** Composite `foreground` at `amount` over an opaque `background` (sRGB). */
function mix(foreground: string, background: string, amount: number): string {
  const front = channels(foreground)
  const back = channels(background)
  return `#${front
    .map((channel, index) => Math.round(channel * amount + back[index] * (1 - amount)))
    .map((channel) => channel.toString(16).padStart(2, '0'))
    .join('')}`
}

describe('Night Shift contrast for #6366', () => {
  it('keeps dim body copy at WCAG AA on page, navigation and panel surfaces', () => {
    const tokens = palette()
    const dim = token(tokens, '--theme-text-dim')
    for (const surface of ['--theme-bg-page', '--theme-bg-nav', '--theme-bg-panel']) {
      const background = token(tokens, surface)
      expect(
        contrast(dim, background),
        `${dim} on ${background} (${surface})`,
      ).toBeGreaterThanOrEqual(4.5)
    }
  })

  it('keeps the DependencyFlowchart lock readable on the blocked node fill', () => {
    const tokens = palette()
    const blockedFill = mix(token(tokens, '--theme-danger'), token(tokens, '--theme-bg-page'), 0.3)
    expect(
      contrast(token(tokens, '--theme-warning'), blockedFill),
      'lock glyph on the 30% danger blocked-node fill',
    ).toBeGreaterThanOrEqual(4.5)

    const flowchart = readFileSync(resolve(SRC_DIRECTORY, 'components/DependencyFlowchart.tsx'), 'utf8')
    // The lock is inline SVG tinted by `currentColor`, never an emoji or an
    // icon font, so it keeps the Night Shift token it is drawn with.
    expect(flowchart).toContain('color="var(--theme-warning)"')
    expect(flowchart).toMatch(/<svg[^>]*stroke="currentColor"/)
    expect(flowchart).not.toMatch(/[\u{1F512}\u{1F513}]/u)
  })
})
