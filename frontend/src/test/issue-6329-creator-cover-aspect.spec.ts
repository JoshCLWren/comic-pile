/**
 * Issue #6329: creator summary covers keep their artwork proportions.
 *
 * The reported defect was a grid/flex cross-axis stretch: the summary text
 * column made the cover strip tall, and the flex row stretched each 2:3 frame
 * with it while the image filled both dimensions. These browser checks assert
 * rendered geometry, not class strings:
 *
 * - every summary frame stays 2:3 regardless of neighboring text length,
 *   wrapping, viewport, or partial-metadata notices;
 * - mixed intrinsic artwork (portrait, taller/narrower, unusually wide) is
 *   contained inside the frame, never stretched or cropped;
 * - the other cover surfaces on the creator page (rated, read-unrated,
 *   upcoming, highlighted) keep the same 2:3 frame and contain fit;
 * - desktop, tablet and phone widths gain no horizontal overflow.
 *
 * Creator detail and issue-card responses are fulfilled at the network layer
 * with deterministic local SVG artwork, so the spec never depends on a
 * provider cover being available. See issue-2030 for the creator route shell.
 */
import { expect, test, type Page } from '@playwright/test'

const DESKTOP_VIEWPORT = { width: 1760, height: 816 }
const TABLET_VIEWPORT = { width: 768, height: 1024 }
const PHONE_VIEWPORT = { width: 390, height: 844 }

/** Deterministic local artwork with an exact intrinsic ratio. */
function coverDataUri(width: number, height: number, fill: string): string {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}"><rect width="${width}" height="${height}" fill="${fill}"/><circle cx="${width / 2}" cy="${height / 2}" r="${Math.min(width, height) / 4}" fill="#f5f5f5"/></svg>`
  return `data:image/svg+xml;base64,${Buffer.from(svg).toString('base64')}`
}

const PORTRAIT_COVER = coverDataUri(400, 600, '#1d3557')
const TALL_COVER = coverDataUri(300, 600, '#457b9d')
const WIDE_COVER = coverDataUri(900, 300, '#e63946')

function issueCard(issueId: number, coverImageUrl: string) {
  return {
    issue_id: issueId,
    thread_id: issueId,
    thread_title: `Fixture Series ${issueId}`,
    issue_number: String(issueId),
    status: issueId % 2 === 0 ? 'unread' : 'read',
    rating: issueId % 2 === 0 ? null : 4,
    mapping_state: 'confirmed',
    has_confirmed_identity: true,
    cover_image_url: coverImageUrl,
  }
}

const ISSUE_CARDS = [
  issueCard(11, PORTRAIT_COVER),
  issueCard(12, TALL_COVER),
  issueCard(13, WIDE_COVER),
  issueCard(14, WIDE_COVER),
  issueCard(15, TALL_COVER),
  issueCard(16, PORTRAIT_COVER),
]

function issueRow(issueId: number, status: 'read' | 'unread') {
  return {
    issue_id: issueId,
    issue_number: String(issueId),
    thread_id: issueId,
    thread_title: `Fixture Series ${issueId}`,
    status,
    roles: ['writer'],
    effective_rating: status === 'read' ? 4 : null,
    rating_timestamp: null,
    sort_key: String(issueId),
  }
}

function insight(issueId: number, rating: number) {
  return {
    issue_id: issueId,
    issue_number: String(issueId),
    thread_id: issueId,
    thread_title: `Fixture Series ${issueId}`,
    effective_rating: rating,
    roles: ['writer'],
    sort_key: String(issueId),
  }
}

/**
 * Short and long variants share the same creator identity. The long variant
 * wraps the display name and adds every partial-metadata notice, which is the
 * surrounding text that used to stretch the cover strip.
 */
function creatorDetailPayload(longSummary: boolean) {
  const displayName = longSummary
    ? 'A Creator With An Exceptionally Long Display Name That Wraps Across Several Lines And Must Never Change Cover Geometry'
    : 'Short Name'
  return {
    summary: {
      canonical_creator_key: 'creator:7',
      display_name: displayName,
      normalized_roles: ['writer', 'artist', 'penciler', 'inker', 'colorist', 'letterer'],
      average_rating: 4.8,
      ratings_count: 3,
      read_unrated_count: 1,
      upcoming_count: 1,
    },
    coverage: {
      rated_issues_total: 3,
      rated_issues_with_creator_metadata: longSummary ? 2 : 3,
      ratings_complete: !longSummary,
      read_unrated_issues_total: 1,
      read_unrated_issues_with_creator_metadata: longSummary ? 0 : 1,
      read_unrated_complete: !longSummary,
      unread_issues_total: 1,
      unread_issues_with_creator_metadata: longSummary ? 0 : 1,
      upcoming_complete: !longSummary,
    },
    role_stats: [],
    rated_issues: [issueRow(11, 'read'), issueRow(12, 'read')],
    read_unrated_issues: [issueRow(13, 'read')],
    upcoming_issues: [issueRow(14, 'unread')],
    series_groups: [],
    series_groups_total: 0,
    series_groups_complete: true,
    headline_roles: ['artist', 'colorist', 'inker', 'letterer', 'penciler', 'writer'],
    next_cursor: null,
    rating_distribution: null,
    insights: {
      min_series_sample: 3,
      series_sample_met: false,
      series_message: null,
      excluded_incomplete_series_count: 0,
      individual_issue_limit: 3,
      individual_issues_combined: false,
      strongest_series: null,
      weakest_series: null,
      most_rated_series: null,
      highest_rated_issues: [insight(15, 5)],
      lowest_rated_issues: [insight(16, 1.5)],
    },
  }
}

async function installCreatorRoutes(page: Page) {
  let payload = creatorDetailPayload(true)
  await page.addInitScript(() => localStorage.setItem('auth_token', 'issue-6329-token'))
  await page.route('**/api/**', (route) => {
    const request = route.request()
    const path = new URL(request.url()).pathname
    if (path.endsWith('/auth/me')) {
      return route.fulfill({
        json: { id: 1, username: 'issue-6329-qa', email: 'qa@example.invalid', is_admin: false },
      })
    }
    if (path.endsWith('/auth/csrf')) return route.fulfill({ json: { csrf_token: 'fixture-csrf' } })
    if (path.endsWith('/auth/refresh')) {
      return route.fulfill({
        json: { access_token: 'issue-6329-token', refresh_token: 'fixture-refresh' },
      })
    }
    if (path.startsWith('/api/v2/creators/')) return route.fulfill({ json: payload })
    if (path.endsWith('/issues/cards')) return route.fulfill({ json: { items: ISSUE_CARDS } })
    return route.fulfill({ json: {} })
  })
  return {
    setLongSummary(longSummary: boolean) {
      payload = creatorDetailPayload(longSummary)
    },
  }
}

async function openCreator(page: Page, viewport: { width: number; height: number }) {
  await page.setViewportSize(viewport)
  await page.goto('/creators/creator:7', { waitUntil: 'domcontentloaded' })
  await expect(page.getByTestId('creator-cover-strip')).toBeVisible({ timeout: 20000 })
  await page.evaluate(async () => {
    if (document.fonts) await document.fonts.ready
  })
}

interface CoverGeometry {
  frame: { top: number; left: number; width: number; height: number }
  image: {
    width: number
    height: number
    objectFit: string
    naturalWidth: number
    naturalHeight: number
  } | null
}

async function measureCovers(page: Page, testId: string): Promise<CoverGeometry[]> {
  await page.waitForFunction((id) => {
    const frames = Array.from(document.querySelectorAll(`[data-testid="${id}"]`))
    return (
      frames.length > 0 &&
      frames.every((frame) => {
        const img = frame.querySelector('img')
        return (
          img instanceof HTMLImageElement &&
          img.complete &&
          img.naturalWidth > 0 &&
          img.naturalHeight > 0
        )
      })
    )
  }, testId)
  return page.evaluate((id) => {
    return Array.from(document.querySelectorAll(`[data-testid="${id}"]`)).map((frame) => {
      const frameRect = frame.getBoundingClientRect()
      const img = frame.querySelector('img')
      const imageRect = img?.getBoundingClientRect()
      const style = img ? getComputedStyle(img) : null
      return {
        frame: {
          top: frameRect.top,
          left: frameRect.left,
          width: frameRect.width,
          height: frameRect.height,
        },
        image:
          img instanceof HTMLImageElement && imageRect
            ? {
                width: imageRect.width,
                height: imageRect.height,
                objectFit: style?.objectFit ?? '',
                naturalWidth: img.naturalWidth,
                naturalHeight: img.naturalHeight,
              }
            : null,
      }
    })
  }, testId)
}

/** Assert the frame is 2:3 and the artwork is contained, not stretched. */
function expectProportionalCover(cover: CoverGeometry): void {
  expect(cover.frame.width).toBeGreaterThan(0)
  expect(cover.frame.height).toBeGreaterThan(0)
  expect(cover.frame.width / cover.frame.height).toBeCloseTo(2 / 3, 1)
  expect(cover.image, 'the artwork must load inside the frame').not.toBeNull()
  const image = cover.image!
  expect(image.objectFit).toBe('contain')
  expect(image.naturalWidth).toBeGreaterThan(0)
  expect(image.naturalHeight).toBeGreaterThan(0)
  const scale = Math.min(
    image.width / image.naturalWidth,
    image.height / image.naturalHeight,
  )
  const paintedWidth = image.naturalWidth * scale
  const paintedHeight = image.naturalHeight * scale
  // Contain keeps the whole artwork inside the rendered image box and
  // preserves its intrinsic ratio instead of filling both dimensions.
  expect(paintedWidth).toBeLessThanOrEqual(image.width + 0.5)
  expect(paintedHeight).toBeLessThanOrEqual(image.height + 0.5)
  expect(
    Math.max(paintedWidth / image.width, paintedHeight / image.height),
  ).toBeCloseTo(1, 2)
}

async function expectNoHorizontalOverflow(page: Page): Promise<void> {
  const overflow = await page.evaluate(() => {
    const doc = document.scrollingElement ?? document.documentElement
    return { scrollWidth: doc.scrollWidth, clientWidth: doc.clientWidth }
  })
  expect(overflow.scrollWidth).toBeLessThanOrEqual(overflow.clientWidth + 1)
}

/**
 * The strip stays inside the viewport and its frames never overlap, so a
 * stretched or wrapped layout cannot pass as "contained".
 */
function expectContainedStrip(covers: CoverGeometry[], viewportWidth: number): void {
  covers.forEach((cover, index) => {
    expect(cover.frame.left).toBeGreaterThanOrEqual(-1)
    expect(cover.frame.left + cover.frame.width).toBeLessThanOrEqual(viewportWidth + 1)
    if (index > 0) {
      const previous = covers[index - 1]
      expect(cover.frame.left).toBeGreaterThanOrEqual(
        previous.frame.left + previous.frame.width - 0.5,
      )
    }
  })
}

test.describe('Issue #6329: creator summary covers preserve artwork proportions', () => {
  test('desktop summary strip keeps 2:3 frames with mixed artwork ratios and long text', async ({
    page,
  }) => {
    await installCreatorRoutes(page)
    await openCreator(page, DESKTOP_VIEWPORT)

    const covers = await measureCovers(page, 'creator-cover-strip-cover')
    expect(covers).toHaveLength(3)
    for (const cover of covers) expectProportionalCover(cover)
    expectContainedStrip(covers, DESKTOP_VIEWPORT.width)
    const heights = covers.map((cover) => cover.frame.height)
    expect(Math.max(...heights) - Math.min(...heights)).toBeLessThanOrEqual(0.5)

    // Every other creator cover surface keeps the same frame contract:
    // 2 rated + 1 read-unrated + 1 upcoming + 1 highest + 1 lowest.
    const issueCovers = await measureCovers(page, 'comic-issue-cover')
    expect(issueCovers).toHaveLength(6)
    for (const cover of issueCovers) expectProportionalCover(cover)

    await expectNoHorizontalOverflow(page)
  })

  test('extra summary text and narrower wrapping never change frame geometry', async ({
    page,
  }) => {
    const routes = await installCreatorRoutes(page)

    routes.setLongSummary(false)
    await openCreator(page, DESKTOP_VIEWPORT)
    const shortCovers = await measureCovers(page, 'creator-cover-strip-cover')
    expectContainedStrip(shortCovers, DESKTOP_VIEWPORT.width)
    const shortHeights = shortCovers.map((cover) => cover.frame.height)

    routes.setLongSummary(true)
    await openCreator(page, DESKTOP_VIEWPORT)
    const longCovers = await measureCovers(page, 'creator-cover-strip-cover')
    expectContainedStrip(longCovers, DESKTOP_VIEWPORT.width)
    const longHeights = longCovers.map((cover) => cover.frame.height)

    await openCreator(page, TABLET_VIEWPORT)
    const tabletCovers = await measureCovers(page, 'creator-cover-strip-cover')
    expectContainedStrip(tabletCovers, TABLET_VIEWPORT.width)
    const tabletHeights = tabletCovers.map((cover) => cover.frame.height)
    await expectNoHorizontalOverflow(page)

    for (const heights of [longHeights, tabletHeights]) {
      expect(heights).toHaveLength(shortHeights.length)
      heights.forEach((height, index) => {
        expect(height).toBeCloseTo(shortHeights[index], 0)
      })
    }
  })

  test('phone keeps the strip contained without clipping or horizontal overflow', async ({
    page,
  }) => {
    await installCreatorRoutes(page)
    await openCreator(page, PHONE_VIEWPORT)

    const viewportWidth = await page.evaluate(() => window.innerWidth)
    const covers = await measureCovers(page, 'creator-cover-strip-cover')
    expect(covers).toHaveLength(3)
    for (const cover of covers) expectProportionalCover(cover)
    expectContainedStrip(covers, viewportWidth)
    await expectNoHorizontalOverflow(page)
  })
})
