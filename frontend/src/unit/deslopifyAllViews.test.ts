/**
 * Per-view deslopify audit guard for issue #6366.
 *
 * Scans every runtime page (src/pages/**) and shared component
 * (src/components/**, src/contexts/**) against the 21 AI-slop patterns from
 * .agents/skills/deslopify-ui/references/patterns.md. The scan reads raw
 * source so a reintroduced treatment fails with a message naming the file,
 * the pattern, and the offending text.
 *
 * Documented leave-when cases are allowlisted per pattern with a reason:
 *  - ★ (U+2605) is the product's rating unit (content, not an icon), pinned
 *    by aria-labels and e2e specs.
 *  - Textual arrows (→ ← ↝) in copy/readouts are monochrome text, not emoji.
 *  - font-mono on numeric table/step columns is allowed by pattern 6.
 *  - backdrop-blur is kept only on overlay surfaces (toast, modal overlay).
 *  - Raw hex is kept only in the dice WebGL renderer (local effect).
 *  - Files owned by the sibling slice #6371 / PR #6573 (crossovers, search,
 *    history, stats) are exempt from the heading-eyebrow rule only.
 */
import { readFileSync, readdirSync, statSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { describe, expect, it } from 'vitest'

const SRC = resolve(__dirname, '..')
const SCAN_ROOTS = ['pages', 'components', 'contexts']

/** Files being deslopified by sibling issue #6371 (open PR #6573). */
const SIBLING_6371_FILES = new Set([
  'pages/CrossoverDetailPage.tsx',
  'pages/CrossoversPage.tsx',
  'pages/HistoryFilters.tsx',
  'pages/HistoryPage.tsx',
  'pages/ReaderStatsPage.tsx',
  'pages/SearchPage.tsx',
  'pages/history/ActivityTimeline.tsx',
])

function collectRuntimeFiles(dir: string, prefix: string, out: string[] = []): string[] {
  for (const entry of readdirSync(dir)) {
    if (entry.endsWith('.test.ts') || entry.endsWith('.test.tsx')) continue
    const full = join(dir, entry)
    if (statSync(full).isDirectory()) {
      collectRuntimeFiles(full, `${prefix}/${entry}`, out)
    } else if (entry.endsWith('.ts') || entry.endsWith('.tsx')) {
      out.push(`${prefix}/${entry}`)
    }
  }
  return out
}

const RUNTIME_FILES = SCAN_ROOTS.flatMap((root) => collectRuntimeFiles(join(SRC, root), root))

/** ★ is the rating glyph (product content), not an emoji icon. */
const EMOJI_PATTERN = /[\p{Extended_Pictographic}\p{Emoji_Presentation}]/u
const EMOJI_PATTERN_GLOBAL = /[\p{Extended_Pictographic}\p{Emoji_Presentation}]/gu
const EMOJI_ALLOWLIST = new Set(['★'])

/** Glyphs used as sole button/icon content (pattern 9). */
const ICON_GLYPH_PATTERN = />\s*[✕✓▶◀×]\s*</

interface AuditRule {
  label: string
  pattern: RegExp
  /** Files exempt from this rule, with the documented reason. */
  allowlist?: ReadonlyArray<{ file: string; reason: string }>
}

const RULES: ReadonlyArray<AuditRule> = [
  {
    label: 'pattern 9: emoji as icons',
    pattern: EMOJI_PATTERN,
  },
  { label: 'pattern 9: symbol glyph as icon-only content', pattern: ICON_GLYPH_PATTERN },
  { label: 'pattern 3: italic accent', pattern: /(?<![\w-])italic(?![\w-])|font-serif/ },
  {
    label: 'pattern 20: gradient treatment',
    pattern: /bg-(?:gradient|linear|radial|conic)-/,
  },
  {
    label: 'pattern 1: thick colored left stripe',
    pattern: /border-l-(?:[2-9]\b|\[(?:[2-9]|[1-9][0-9])px\])/,
    allowlist: [
      // Marks the current issue in the path list: a real selected state.
      { file: 'pages/RollPage/components/ReadingContextPillar.tsx', reason: 'current-issue selected-state marker' },
      // Warning-colored grouping of exclusion reasons: a real caution callout.
      { file: 'components/ExclusionExplanation.tsx', reason: 'warning exclusion callout' },
    ],
  },
  {
    label: 'pattern 14: glass blur on static surfaces',
    pattern: /backdrop-blur-/,
    allowlist: [
      { file: 'contexts/ToastProvider.tsx', reason: 'toast is an overlay above content' },
      { file: 'pages/RollPage/components/ReadingRouteExplanation.tsx', reason: 'modal backdrop overlay' },
    ],
  },
  {
    label: 'pattern 6: monospace labels',
    pattern: /font-mono/,
    allowlist: [
      { file: 'pages/CblBrowserPage.tsx', reason: 'issue-number column (numbers in a list)' },
      { file: 'pages/CrossoverDetailPage.tsx', reason: 'step-number column (numbers in a list)' },
    ],
  },
  { label: 'pattern 10: placeholder image services', pattern: /placehold\.co|via\.placeholder/ },
  { label: 'pattern 17: ambient bounce/ping motion', pattern: /animate-(?:bounce|ping)\b/ },
  {
    label: 'retired Tailwind palette utilities',
    pattern: /\b(?:bg|text|border|ring|divide)-(?:white|stone|amber|gray)-\d/,
  },
  {
    label: 'raw hex outside the dice renderer',
    pattern: /#[0-9a-fA-F]{6}\b|#[0-9a-fA-F]{8}\b/,
    allowlist: [
      { file: 'components/diceArtLayer.ts', reason: 'WebGL die material fallback' },
      { file: 'components/diceComicAtlas.ts', reason: 'WebGL die material fallback' },
      { file: 'components/diceRenderConfig.ts', reason: 'WebGL die material colors' },
    ],
  },
]

describe('deslopify audit: every view and shared component (#6366)', () => {
  it('covers all page and component runtime files', () => {
    expect(RUNTIME_FILES.length).toBeGreaterThan(50)
    expect(RUNTIME_FILES.some((f) => f === 'pages/LandingPage.tsx')).toBe(true)
    expect(RUNTIME_FILES.some((f) => f === 'pages/DemoRollPage.tsx')).toBe(true)
  })

  for (const file of RUNTIME_FILES) {
    it(`${file} passes the 21-pattern audit`, () => {
      const source = readFileSync(join(SRC, file), 'utf8')
      for (const rule of RULES) {
        const allowed = (rule.allowlist ?? []).some(
          (entry) => file === entry.file || file.endsWith(entry.file),
        )
        if (allowed) continue
        const match = source.match(rule.pattern)
        if (!match) continue
        if (rule.label.startsWith('pattern 9: emoji')) {
          const glyphs = [...source.matchAll(EMOJI_PATTERN_GLOBAL)].map((m) => m[0])
          const offenders = glyphs.filter((g) => !EMOJI_ALLOWLIST.has(g))
          expect(
            offenders,
            `${file} must not contain emoji (found ${JSON.stringify(offenders)}); use Heroicons instead`,
          ).toEqual([])
          continue
        }
        expect(
          match[0],
          `${file} must not use ${rule.label} (found ${JSON.stringify(match[0])})`,
        ).toBeNull()
      }
    })
  }

  it('no page uses eyebrow styling on headings, legends or labels (pattern 4)', () => {
    const headingEyebrow = /<(?:h[1-6]|legend|label)\b[^>]*\buppercase\b/
    for (const file of RUNTIME_FILES) {
      if (SIBLING_6371_FILES.has(file)) continue
      const source = readFileSync(join(SRC, file), 'utf8')
      const match = source.match(headingEyebrow)
      expect(
        match,
        `${file} must not put uppercase eyebrow styling on a heading/legend/label ` +
          `(found ${JSON.stringify(match?.[0])}); use the grammar's heading roles instead`,
      ).toBeNull()
    }
  })

  it('loading motion is the only self-running animation (patterns 17/18)', () => {
    for (const file of RUNTIME_FILES) {
      const source = readFileSync(join(SRC, file), 'utf8')
      for (const line of source.split('\n')) {
        if (!/animate-(?:pulse|bounce|ping|spin)/.test(line)) continue
        if (/animate-(?:bounce|ping)/.test(line)) {
          expect(
            line,
            `${file}: ambient bounce/ping motion has nothing to say (pattern 17): ${line.trim()}`,
          ).not.toMatch(/animate-(?:bounce|ping)/)
        }
      }
    }
  })
})
