import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router-dom'
import { describe, expect, it } from 'vitest'
import HelpPage from '../pages/HelpPage'
import MorePage from '../pages/MorePage'

/**
 * Regression guard for the auth, landing and static slice of the deslopify
 * audit (#6367). Behavior tests own the pages' contracts; these assertions keep
 * the decorative treatments the audit removed from quietly returning.
 *
 * The scan intentionally checks treatments, not copy, so a future rewrite of
 * reader-facing words never has to edit this file.
 */
const SLICE_FILES = [
  'LandingPage.tsx',
  'DemoRollPage.tsx',
  'LoginPage.tsx',
  'RegisterPage.tsx',
  'ForgotPasswordPage.tsx',
  'ResetPasswordPage.tsx',
  'NotFoundPage.tsx',
  'HelpPage.tsx',
  'WhatsNewPage.tsx',
  'MorePage.tsx',
].map(file => resolve(__dirname, '../pages', file))

const EMOJI_PATTERN = /[\p{Extended_Pictographic}\p{Emoji_Presentation}]/u

describe('deslopified auth, landing and static surfaces (#6367)', () => {
  it('keeps glossary terms as real section headings instead of eyebrow labels', () => {
    render(
      <MemoryRouter>
        <HelpPage />
      </MemoryRouter>,
    )

    const terms = screen.getAllByTestId('glossary-term')
    expect(terms.length).toBeGreaterThan(0)
    for (const term of terms) {
      expect(term.tagName).toBe('H2')
      expect(term.className).not.toContain('uppercase')
      expect(term.className).not.toContain('tracking-widest')
    }
  })

  it('renders the More groups as ordinary section headings, not eyebrow labels', () => {
    render(
      <MemoryRouter>
        <MorePage />
      </MemoryRouter>,
    )

    // The groups are real sections with headings; a regression to decorative
    // uppercase labels drops them out of the heading role entirely.
    const groupHeadings = screen.getAllByRole('heading', { level: 2 })
    expect(groupHeadings.length).toBeGreaterThanOrEqual(2)
    for (const heading of groupHeadings) {
      expect(heading.className).not.toContain('uppercase')
      expect(heading.className).not.toContain('tracking-widest')
    }
  })

  it('keeps the slice free of decorative slop treatments', () => {
    const forbidden = [
      ['monospace labels', /\bfont-mono\b/],
      ['colored italic accents', /\bitalic\b/],
      ['gradient fills', /\bbg-gradient-/],
      ['glass surfaces', /\bbackdrop-blur-/],
      ['pulsing or bouncing motion', /\banimate-(pulse|bounce|ping)\b/],
      ['colored card stripes', /\bborder-l-[2-9]/],
      ['oversized glows', /\bblur-3xl\b/],
      ['hover-dimmed text', /\bhover:opacity-\d/],
    ] as const

    for (const file of SLICE_FILES) {
      const source = readFileSync(file, 'utf8')
      for (const [label, pattern] of forbidden) {
        expect(source, `${file} contains ${label}`).not.toMatch(pattern)
      }
      expect(source, `${file} contains an emoji icon`).not.toMatch(EMOJI_PATTERN)
    }
  })

  it('only keeps the sanctioned landing brand tagline as a page eyebrow', () => {
    for (const file of SLICE_FILES) {
      const source = readFileSync(file, 'utf8')
      const eyebrows = source.match(/\beyebrow=/g) ?? []
      const expected = file.endsWith('LandingPage.tsx') ? 1 : 0
      expect(eyebrows.length, `${file} eyebrow prop count`).toBe(expected)
    }
  })
})
