import { describe, expect, it } from 'vitest'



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



describe('issue cover render guard (#5433)', () => {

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
})
