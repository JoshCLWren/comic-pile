import '@testing-library/jest-dom/vitest'
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router-dom'
import { describe, expect, it } from 'vitest'
import HelpPage from '../pages/HelpPage'
import MorePage from '../pages/MorePage'

const SLICE_PAGES = [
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
] as const

function readPageSource(page: (typeof SLICE_PAGES)[number]): string {
  return readFileSync(resolve(__dirname, '../pages', page), 'utf-8')
}

describe('public page deslopify guard (issue #6404)', () => {
  it('renders every glossary term as an h2 without eyebrow treatments', () => {
    render(
      <MemoryRouter initialEntries={['/glossary']}>
        <HelpPage />
      </MemoryRouter>,
    )

    const terms = screen.getAllByTestId('glossary-term')
    expect(terms.length).toBeGreaterThan(0)

    for (const term of terms) {
      expect(term.tagName.toLowerCase()).toBe('h2')
      expect(term.className, `glossary term "${term.textContent}" must not use uppercase`).not.toMatch(
        /\buppercase\b/,
      )
      expect(
        term.className,
        `glossary term "${term.textContent}" must not use tracking-widest`,
      ).not.toMatch(/\btracking-widest\b/)
    }
  })

  it('renders More page group headings as h2 without eyebrow classes', () => {
    render(
      <MemoryRouter initialEntries={['/more']}>
        <MorePage />
      </MemoryRouter>,
    )

    const headings = screen.getAllByRole('heading', { level: 2 })
    expect(headings.length).toBeGreaterThan(0)

    for (const heading of headings) {
      expect(heading.tagName.toLowerCase()).toBe('h2')
      expect(heading.className, `More heading "${heading.textContent}" must not use uppercase`).not.toMatch(
        /\buppercase\b/,
      )
      expect(
        heading.className,
        `More heading "${heading.textContent}" must not use eyebrow tracking`,
      ).not.toMatch(/\btracking-(widest|\[[^\]]+\])\b/)
      expect(heading.className, `More heading "${heading.textContent}" must not use eyebrow size`).not.toMatch(
        /\btext-\[10px\]\b/,
      )
    }
  })

  it('source-scans the ten slice pages for forbidden deslopify treatments', () => {
    const forbidden: Array<{ label: string; pattern: RegExp }> = [
      { label: 'font-mono', pattern: /\bfont-mono\b/ },
      { label: 'italic', pattern: /\bitalic\b/ },
      { label: 'bg-gradient-', pattern: /bg-gradient-/ },
      { label: 'backdrop-blur-', pattern: /backdrop-blur-/ },
      { label: 'animate-(pulse|bounce|ping)', pattern: /\banimate-(pulse|bounce|ping)\b/ },
      { label: 'border-l-[2-9]', pattern: /\bborder-l-[2-9]\b/ },
      { label: 'blur-3xl', pattern: /\bblur-3xl\b/ },
      { label: 'hover:opacity-*', pattern: /\bhover:opacity-/ },
      {
        label: 'emoji (Extended_Pictographic / Emoji_Presentation)',
        pattern: /[\p{Extended_Pictographic}\p{Emoji_Presentation}]/u,
      },
    ]

    const violations: string[] = []

    for (const page of SLICE_PAGES) {
      const source = readPageSource(page)
      for (const { label, pattern } of forbidden) {
        if (pattern.test(source)) {
          violations.push(`${page}: contains forbidden treatment ${label}`)
        }
      }
    }

    expect(violations).toEqual([])
  })

  it('only LandingPage passes an eyebrow prop among the ten slice pages', () => {
    const pagesWithEyebrow = SLICE_PAGES.filter((page) => /\beyebrow\s*=/.test(readPageSource(page)))

    expect(pagesWithEyebrow).toEqual(['LandingPage.tsx'])
  })
})
