import { describe, expect, it } from 'vitest'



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

  it('lets no surface bind a stored cover unsized, the Rate backdrop included (#8407)', () => {
    const tag = '<ImageWithLoading src={originalUrl} alt="" />'
    expect(
      coverBindingViolations('pages/RollPage/components/RateCoverBackdrop.tsx', tag),
    ).toHaveLength(1)
  })
})
