import '@testing-library/jest-dom/vitest'
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { render, screen } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { describe, expect, it } from 'vitest'
import HelpPage from '../pages/HelpPage'
import MorePage from '../pages/MorePage'
import { GLOSSARY_TERMS } from '../utils/glossaryTerms'

/**
 * Cross-page regression guard for the public-page deslopify slice (#6404).
 *
 * The slice covers the ten public pages listed in SLICE_PAGES. This guard
 * asserts treatments and structure only — never reader-facing copy — so copy
 * edits do not require touching this file. The source scan below reads each
 * page's raw source; reintroducing a forbidden treatment fails the build with
 * a message naming the file and the treatment.
 */

const SLICE_PAGES = [
  'LandingPage',
  'DemoRollPage',
  'LoginPage',
  'RegisterPage',
  'ForgotPasswordPage',
  'ResetPasswordPage',
  'NotFoundPage',
  'HelpPage',
  'WhatsNewPage',
  'MorePage',
] as const

type SlicePage = (typeof SLICE_PAGES)[number]

/** MorePage renders one labelled section and h2 per link group. */
const MORE_GROUP_COUNT = 2

const PAGES_DIRECTORY = resolve(__dirname, '../pages')

function pageSource(page: SlicePage): string {
  return readFileSync(resolve(PAGES_DIRECTORY, `${page}.tsx`), 'utf-8')
}

const FORBIDDEN_TREATMENTS: ReadonlyArray<{ label: string; pattern: RegExp }> = [
  { label: 'font-mono', pattern: /font-mono/ },
  { label: 'italic', pattern: /(?<![\w-])italic(?![\w-])/ },
  {
    label: 'bg-gradient-*, bg-linear-*, bg-radial-* or bg-conic-*',
    // Tailwind 4 canonicalises gradients as bg-linear-* / bg-radial-* / bg-conic-*.
    pattern: /bg-(?:gradient|linear|radial|conic)-/,
  },
  { label: 'backdrop-blur-', pattern: /backdrop-blur-/ },
  { label: 'animate-pulse, animate-bounce or animate-ping', pattern: /animate-(pulse|bounce|ping)\b/ },
  {
    label: 'border-l with a 2-9 width or an arbitrary 2-99px thickness',
    pattern: /border-l-(?:[2-9]\b|\[(?:[2-9]|[1-9][0-9])px\])/,
  },
  { label: 'blur-3xl', pattern: /blur-3xl/ },
  { label: 'hover:opacity-*', pattern: /hover:opacity-/ },
]

const EMOJI_PATTERN = /[\p{Extended_Pictographic}\p{Emoji_Presentation}]/u

describe('public pages deslopify guard (#6404)', () => {
  it('renders every glossary term as an h2 without uppercase or tracking-widest', () => {
    render(
      <MemoryRouter initialEntries={['/glossary']}>
        <HelpPage />
      </MemoryRouter>,
    )

    const termHeadings = screen.getAllByTestId('glossary-term')
    expect(termHeadings).toHaveLength(GLOSSARY_TERMS.length)
    for (const heading of termHeadings) {
      expect(heading.tagName).toBe('H2')
      expect(
        heading.className,
        `glossary term heading must not use eyebrow styling: "${heading.className}"`,
      ).not.toMatch(/uppercase|tracking-widest/)
    }
  })

  it('renders each More group heading as an h2 without eyebrow classes', () => {
    const { container } = render(
      <MemoryRouter>
        <MorePage />
      </MemoryRouter>,
    )

    const headings = container.querySelectorAll('h2')
    expect(
      headings.length,
      `MorePage must render ${MORE_GROUP_COUNT} group headings; found ${headings.length}`,
    ).toBe(MORE_GROUP_COUNT)
    const sections = container.querySelectorAll('section[aria-labelledby]')
    expect(
      sections.length,
      'every More group section needs aria-labelledby; a missing attribute must fail the guard instead of silently skipping that group',
    ).toBe(headings.length)
    for (const section of sections) {
      const heading = section.querySelector('h2')
      expect(heading, 'each More group section must label an h2').not.toBeNull()
      expect(section.getAttribute('aria-labelledby')).toBe(heading?.id)
      expect(
        heading?.className,
        `More group heading must not use eyebrow styling: "${heading?.className}"`,
      ).not.toMatch(/uppercase|tracking-|text-\[10px\]/)
    }
  })

  for (const page of SLICE_PAGES) {
    it(`${page}.tsx carries no forbidden treatments`, () => {
      const source = pageSource(page)
      for (const { label, pattern } of FORBIDDEN_TREATMENTS) {
        const found = source.match(pattern)?.[0] ?? null
        expect(
          found,
          `${page}.tsx must not use ${label} (found "${found}")`,
        ).toBeNull()
      }
      const emoji = source.match(EMOJI_PATTERN)?.[0] ?? null
      expect(
        emoji,
        `${page}.tsx must not contain emoji (found ${JSON.stringify(emoji)}); use Heroicons instead`,
      ).toBeNull()
    })
  }

  it('lets only LandingPage pass an eyebrow prop to the shared page frame', () => {
    for (const page of SLICE_PAGES) {
      const passesEyebrow = /\beyebrow\s*=/.test(pageSource(page))
      if (page === 'LandingPage') {
        expect(
          passesEyebrow,
          'LandingPage is the one slice page allowed to pass an eyebrow prop',
        ).toBe(true)
      } else {
        expect(
          passesEyebrow,
          `${page}.tsx must not pass an eyebrow prop; only LandingPage may`,
        ).toBe(false)
      }
    }
  })
})
