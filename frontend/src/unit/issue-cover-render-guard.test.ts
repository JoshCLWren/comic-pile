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
 * #6722 sizing inventory. Every mounted cover must request the Comic Vine
 * variant for its actual rendered size via `coverUrlForDisplay` at the
 * consumer/helper boundary (never inside `ImageWithLoading`'s preload
 * lifecycle): tiny thumbnails ask for `compact`, ordinary cards for
 * `standard`/`featured`, and only a genuine full-size viewer/Rate surface
 * asks for `full` (`original`). A new cover surface must be added here with
 * its intended size(s); changing a surface's size must update its entry.
 * `ComicIssueCard` is `dynamic` because the size flows from its typed
 * `variant` prop (`compact` | `standard` | `featured`).
 */
const COVER_DISPLAY_SIZE_BY_FILE = new Map<string, ReadonlySet<string>>([
  ['components/AddSeriesFromComicVineDialog.tsx', new Set(['compact', 'standard'])],
  ['components/AddToComicPileDialog.tsx', new Set(['compact'])],
  ['components/AmbientCoverGallery.tsx', new Set(['compact'])],
  ['components/ComicIssueCard.tsx', new Set(['compact', 'standard', 'featured', 'dynamic'])],
  ['components/ComicVineSearchDialog.tsx', new Set(['compact', 'standard'])],
  ['components/ComicVineSeriesResults.tsx', new Set(['compact'])],
  ['components/DiceFallbackSurface.tsx', new Set(['compact'])],
  ['components/readingLists/ReadingListCoverStrip.tsx', new Set(['compact'])],
  ['components/readingLists/ReadingListTransitMap.tsx', new Set(['compact'])],
  ['pages/RollPage/components/ComicIdentity.tsx', new Set(['full'])],
  ['pages/RollPage/components/ManualRatingView.tsx', new Set(['full'])],
])

/**
 * Sources already sized by their caller (or not provider art at all), so the
 * consuming component legitimately binds them directly:
 * - `CoverFlight`: the flight URL is the warm `featured` (or already-painted
 *   die-face `compact`) art from `useRateTransition`.
 * - `RateCoverBackdrop`: `originalUrl` is sized `full` by `RollPage/index`
 *   and `warmUrl` is the warm `featured` art from the rate transition.
 * - `AppearanceCustomizer`: a bundled local SVG sample, never provider art.
 */
const PRESIZED_COVER_SRCS = new Map<string, ReadonlySet<string>>([
  ['components/AppearanceCustomizer.tsx', new Set(['previewCoverSrc'])],
  ['pages/RollPage/components/CoverFlight.tsx', new Set(['flight.url'])],
  ['pages/RollPage/components/RateCoverBackdrop.tsx', new Set(['originalUrl', 'warmUrl'])],
])

function escapeRegExp(text: string): string {
  return text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
}

/** The literal (or `dynamic`) display size of a `coverUrlForDisplay` call, if any. */
function displaySizeOfCall(call: string): string | null {
  const literal = /,\s*'([A-Za-z]+)'\s*\)/.exec(call)
  if (literal) return literal[1]
  return /,\s*[A-Za-z_$][\w$]*\s*\)/.test(call) ? 'dynamic' : null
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

  it('requests each mounted cover at the variant for its rendered size (#6722)', () => {
    const files = collectSourceFiles(SOURCE_ROOT).filter((file) => {
      const rel = relativeToSource(file)
      return !rel.startsWith('unit/') && !rel.startsWith('test/') && !RAW_IMG_ALLOWLIST.has(rel)
    })
    const violations: string[] = []
    const coverImageSrc = /<(?:ImageWithLoading|WarmCoverImage)\b[\s\S]{0,600}?src=\{([^}]+)\}/g

    for (const file of files) {
      const rel = relativeToSource(file)
      const content = readFileSync(file, 'utf-8')
      coverImageSrc.lastIndex = 0
      for (const match of content.matchAll(coverImageSrc)) {
        const expr = (match[1] ?? '').replace(/\s*\?\?\s*(?:''|"")\s*$/, '').trim()
        if (PRESIZED_COVER_SRCS.get(rel)?.has(expr)) continue

        let size: string | null = null
        if (expr.startsWith('coverUrlForDisplay(')) {
          size = displaySizeOfCall(expr)
        } else if (/^[A-Za-z_$][\w$]*$/.test(expr)) {
          const assignment = new RegExp(`\\bconst\\s+${escapeRegExp(expr)}\\s*=\\s*(coverUrlForDisplay\\([\\s\\S]*?\\))`).exec(content)
          if (assignment?.[1]) size = displaySizeOfCall(assignment[1])
        }
        const allowed = COVER_DISPLAY_SIZE_BY_FILE.get(rel)
        if (size == null || !allowed) {
          violations.push(
            `${rel}: cover src {${expr}} is not sized via coverUrlForDisplay; ` +
              'route it through coverUrlForDisplay at the consumer boundary or inventory it as pre-sized',
          )
        } else if (!allowed.has(size)) {
          violations.push(
            `${rel}: cover src {${expr}} requests '${size}' but this surface is inventoried for ` +
              `${[...allowed].join('/')} (#6722); update the surface size and its inventory together`,
          )
        }
      }
    }

    expect(violations, violations.join('\n')).toHaveLength(0)
  })
})
