import { readdirSync, readFileSync, statSync } from 'fs'
import { join } from 'path'
import { describe, expect, it } from 'vitest'

const SOURCE_ROOT = join(import.meta.dirname, '..')

/**
 * #5433 closure guard: comic/series cover presentation must flow through
 * shared components, never bespoke raw <img> markup.
 *
 * Shared owners:
 * - `components/ImageWithLoading.tsx` is the only raw <img> implementation.
 * - `components/ComicIssueCard.tsx` owns ComicIssueCover / ComicIssueCard.
 * - `components/CompactIssueCardTrigger.tsx` owns compact covered rows.
 * - `components/ComicIssueReadingCard.tsx` composes the shared card.
 *
 * Any new raw <img> in app source is a regression unless it is moved into a
 * shared image component and this allowlist is updated with justification.
 */
const RAW_IMG_ALLOWLIST = new Set(['components/ImageWithLoading.tsx'])

/**
 * Exact `file:src-expression` bindings that deliberately keep provider full
 * resolution. Every other cover-bound `<ImageWithLoading>` must ask
 * `coverUrlForDisplay` for a display size in that same binding (#6722).
 *
 * Exemptions are per binding, not per file: a file that sizes one cover can
 * never smuggle a second raw cover through because it mentions the helper
 * somewhere else.
 */
const SIZED_COVER_EXEMPTIONS = new Map<string, string>([
  [
    'pages/RollPage/components/RateCoverBackdrop.tsx:originalUrl',
    'full-bleed Rate artwork is intentionally the original variant',
  ],
  [
    'pages/RollPage/components/ComicIdentity.tsx:imageUrl',
    'the cover viewer is the explicit full-resolution surface',
  ],
])

const COVER_TOKEN =
  /(cover_image_url|coverImageUrl|coverUrl|image_url|imageUrl|originalUrl)/
const IMAGE_TAG = /<ImageWithLoading\b[^>]*>/g
const SRC_BINDING = /src=\{([^}]*)\}/

/** Report each shared-image binding that passes a stored cover URL unsized. */
export function coverBindingViolations(rel: string, content: string): string[] {
  const violations: string[] = []
  for (const tag of content.match(IMAGE_TAG) ?? []) {
    const expression = SRC_BINDING.exec(tag)?.[1]?.trim()
    if (!expression) continue
    // The binding itself chose a display size, or it uses a resolved local
    // variable (the component tests prove those come from the helper).
    if (expression.includes('coverUrlForDisplay(')) continue
    if (!COVER_TOKEN.test(expression)) continue
    if (SIZED_COVER_EXEMPTIONS.has(`${rel}:${expression}`)) continue
    violations.push(
      `${rel}: binds ${expression} directly; call coverUrlForDisplay(..., size) first`,
    )
  }
  return violations
}

function collectSourceFiles(dir: string): string[] {
  const files: string[] = []
  for (const entry of readdirSync(dir)) {
    const full = join(dir, entry)
    if (statSync(full).isDirectory()) {
      files.push(...collectSourceFiles(full))
    } else if (/\.(tsx|ts)$/.test(entry)) {
      files.push(full)
    }
  }
  return files
}

function relativeToSource(file: string): string {
  return file.slice(SOURCE_ROOT.length + 1)
}

describe('issue cover render guard (#5433)', () => {
  it('does not introduce raw <img> outside shared image components', () => {
    const files = collectSourceFiles(SOURCE_ROOT).filter((file) => {
      const rel = relativeToSource(file)
      return !rel.startsWith('unit/') && !rel.startsWith('test/') && !RAW_IMG_ALLOWLIST.has(rel)
    })
    const violations: string[] = []

    for (const file of files) {
      const rel = relativeToSource(file)
      const content = readFileSync(file, 'utf-8')
      if (/<img\b/.test(content)) {
        violations.push(`${rel}: raw <img> is not allowed; use ComicIssueCover/ImageWithLoading`)
      }
    }

    expect(violations, violations.join('\n')).toHaveLength(0)
  })

  it('chooses a provider display size before binding a cover to the shared image', () => {
    const files = collectSourceFiles(SOURCE_ROOT).filter((file) => {
      const rel = relativeToSource(file)
      return !rel.startsWith('unit/') && !rel.startsWith('test/') && !RAW_IMG_ALLOWLIST.has(rel)
    })
    const violations = files.flatMap((file) =>
      coverBindingViolations(relativeToSource(file), readFileSync(file, 'utf-8')),
    )

    expect(violations, violations.join('\n')).toHaveLength(0)
  })

  it('flags a second unsized cover binding even when the same file sizes another', () => {
    const mixed = `
      <ImageWithLoading src={coverUrlForDisplay(card.cover_image_url, 'compact') ?? ''} />
      <ImageWithLoading src={card.cover_image_url} />
    `
    expect(coverBindingViolations('components/Mixed.tsx', mixed)).toHaveLength(1)
  })

  it('keeps the full-resolution exemptions exact to that binding', () => {
    const tag = '<ImageWithLoading src={originalUrl} alt="" />'
    expect(
      coverBindingViolations('pages/RollPage/components/RateCoverBackdrop.tsx', tag),
    ).toHaveLength(0)
    expect(coverBindingViolations('components/Other.tsx', tag)).toHaveLength(1)
  })

  it('keeps cover image URLs flowing through shared image components', () => {
    const files = collectSourceFiles(SOURCE_ROOT).filter((file) => {
      const rel = relativeToSource(file)
      return !rel.startsWith('unit/') && !rel.startsWith('test/')
    })
    const violations: string[] = []
    // Catch bespoke image rendering: <img src={...cover...}> or similar direct src bindings.
    const bespokeCoverSrc =
      /<img\b[\s\S]{0,200}?src=\{[^}]*(cover_image_url|series_cover_image_url|coverImageUrl|image_url)[^}]*\}/

    for (const file of files) {
      const rel = relativeToSource(file)
      if (RAW_IMG_ALLOWLIST.has(rel)) continue
      const content = readFileSync(file, 'utf-8')
      if (bespokeCoverSrc.test(content)) {
        violations.push(`${rel}: binds cover URL directly to <img>; use ComicIssueCover/ImageWithLoading`)
      }
    }

    expect(violations, violations.join('\n')).toHaveLength(0)
  })
})
