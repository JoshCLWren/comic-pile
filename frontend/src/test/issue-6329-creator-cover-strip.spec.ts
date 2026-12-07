/**
 * Issue #6329: creator summary covers keep their artwork proportions.
 *
 * The production defect (Firefox, 1760x816, Mark Chiarello's page) was that
 * the three summary cover thumbnails rendered tall and narrow with the
 * Wolverine/Hellboy art visibly stretched. The summary grid row is sized by
 * the neighbouring text column, so a `flex` strip without explicit cross-axis
 * alignment stretched its `aspect-ratio` cover frames to that row height, and
 * the artwork then filled the distorted frame with the browser's default
 * `object-fit: fill`.
 *
 * These browser checks measure *rendered* geometry from the live document —
 * bounding boxes, computed fit mode and intrinsic artwork sizes — not Tailwind
 * class strings, because a class-name assertion cannot catch the flex/grid
 * cross-axis stretch that caused the report:
 *
 * - every compact summary frame renders at its intended 2:3 geometry;
 * - neighbouring long summary text and partial-metadata notices never change
 *   frame geometry (the frame height is identical across both payloads);
 * - artwork with intrinsic ratios other than 2:3 (portrait, tall/narrow,
 *   unusually wide) is proportionally contained inside the frame, never
 *   filled, cropped or squeezed, with the whole image element inside the frame;
 * - the strip is neither clipped, overlapping the summary text, nor a source
 *   of horizontal overflow at the reported desktop, tablet and phone widths;
 * - a cover without persisted art is omitted instead of inventing artwork.
 *
 * Artwork is deterministic local SVG data-URI fixtures, so the spec never
 * depends on the external provider being reachable, and no new image pipeline
 * is introduced.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'

/** The viewport from the report, plus tablet and narrow phone widths. */
const DESKTOP_VIEWPORT = { width: 1760, height: 816 }
const TABLET_VIEWPORT = { width: 1024, height: 768 }
const PHONE_VIEWPORT = { width: 390, height: 844 }

/** Compact summary frames are `w-12` wide and 2:3 tall: 48 x 72. */
const FRAME_WIDTH = 48
const FRAME_HEIGHT = 72

function dataUri(width: number, height: number): string {
  const svg =
    `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}">` +
    `<rect width="${width}" height="${height}" fill="#7dd3fc"/></svg>`
  return `data:image/svg+xml;base64,${Buffer.from(svg).toString('base64')}`
}

/** A typical 2:3 portrait cover, a taller/narrower cover, and a wide one. */
const PORTRAIT_COVER = dataUri(400, 600)
const TALL_COVER = dataUri(300, 900)
const WIDE_COVER = dataUri(900, 300)

const COVERED_ISSUES = [
  { issue_id: 11, issue_number: '1', thread_title: 'Wolverine' },
  { issue_id: 12, issue_number: '2', thread_title: 'Hellboy' },
  { issue_id: 13, issue_number: '3', thread_title: 'B.P.R.D.' },
]

function creatorPayload(options: { long: boolean }) {
  const name = options.long
    ? 'Mark Chiarello With An Unusually Long Creator Display Name That Forces The Summary Text Column To Wrap'
    : 'Mark Chiarello'
  const titles = options.long
    ? COVERED_ISSUES.map((issue) => `${issue.thread_title} ${issue.issue_number} Extra Long Series Title That Wraps`)
    : COVERED_ISSUES.map((issue) => issue.thread_title)
  return {
    summary: {
      canonical_creator_key: 'creator:2037',
      display_name: name,
      normalized_roles: ['writer', 'artist'],
      average_rating: 4.8,
      ratings_count: 120,
      read_unrated_count: 2,
      upcoming_count: 1,
    },
    coverage: {
      rated_issues_total: 120,
      rated_issues_with_creator_metadata: 120,
      // Partial coverage renders the long metadata notice beside the strip.
      ratings_complete: !options.long,
      read_unrated_issues_total: 2,
      read_unrated_issues_with_creator_metadata: 2,
      read_unrated_complete: true,
      unread_issues_total: 1,
      unread_issues_with_creator_metadata: 1,
      upcoming_complete: !options.long,
    },
    role_stats: [
      { role: 'writer', issue_count: 120, rated_issue_count: 120, average_rating: 4.8 },
    ],
    series_groups: [],
    series_groups_total: 0,
    series_groups_complete: true,
    headline_roles: ['writer', 'artist'],
    rated_issues: COVERED_ISSUES.map((issue, index) => ({
      issue_id: issue.issue_id,
      issue_number: issue.issue_number,
      thread_id: issue.issue_id,
      thread_title: titles[index],
      status: 'read',
      roles: ['writer'],
      effective_rating: 4.8,
      rating_timestamp: '2026-01-02T00:00:00Z',
      sort_key: String(issue.issue_id),
    })),
    read_unrated_issues: [],
    upcoming_issues: [],
    next_cursor: null,
    rating_distribution: null,
    insights: null,
  }
}

function creatorCards(options: { thirdCoverMissing?: boolean } = {}) {
  return {
    items: COVERED_ISSUES.map((issue, index) => {
      const url =
        index === 2 && options.thirdCoverMissing ? null : [PORTRAIT_COVER, TALL_COVER, WIDE_COVER][index]
      return {
        issue_id: issue.issue_id,
        thread_id: issue.issue_id,
        thread_title: COVERED_ISSUES[index].thread_title,
        issue_number: issue.issue_number,
        status: 'read',
        rating: 4.8,
        mapping_state: 'confirmed',
        has_confirmed_identity: true,
        comicvine_issue_id: `4000-${issue.issue_id}`,
        cover_image_url: url,
      }
    }),
  }
}

async function installCreatorRoutes(page: Page, options: { long: boolean }): Promise<void> {
  await page.route('**/v2/creators/creator*', (route) =>
    route.fulfill({ json: creatorPayload(options) }),
  )
  await page.route('**/v2/issues/cards', (route) =>
    route.fulfill({ json: creatorCards() }),
  )
}

async function openCreatorPage(page: Page): Promise<void> {
  await page.goto('/creators/creator:2037', { waitUntil: 'domcontentloaded' })
  await expect(page.getByTestId('creator-cover-strip')).toBeVisible({ timeout: 20000 })
  // The shared cover renders `opacity-0` until each artwork has loaded.
  await page.waitForFunction(() => {
    const images = Array.from(
      document.querySelectorAll<HTMLImageElement>('[data-testid="creator-cover-strip-cover"] img'),
    )
    return images.length === 3 && images.every((img) => img.complete && img.naturalWidth > 0)
  })
}

interface FrameGeometry {
  width: number
  height: number
  contentWidth: number
  contentHeight: number
  ratio: number
  objectFit: string
  naturalWidth: number
  naturalHeight: number
  naturalRatio: number
  imageWidth: number
  imageHeight: number
  imageLeft: number
  imageRight: number
}

interface StripGeometry {
  frameCount: number
  frames: FrameGeometry[]
  strip: { left: number; right: number; top: number; bottom: number; width: number; height: number } | null
  summaryLeft: number | null
  summaryTop: number | null
  scrollWidth: number
  clientWidth: number
  notice: boolean
  coverNames: string[]
}

/** Read the rendered geometry of the summary strip straight from the live document. */
async function readStripGeometry(page: Page): Promise<StripGeometry> {
  return page.evaluate(() => {
    const strip = document.querySelector('[data-testid="creator-cover-strip"]')
    const frameNodes = Array.from(
      strip?.querySelectorAll('[data-testid="creator-cover-strip-cover"]') ?? [],
    )
    const stripRect = strip?.getBoundingClientRect() ?? null
    const summary = strip?.nextElementSibling?.getBoundingClientRect() ?? null
    const frames = frameNodes.map((frame) => {
      const rect = frame.getBoundingClientRect()
      const img = frame.querySelector('img')
      const imgRect = img?.getBoundingClientRect() ?? null
      const naturalWidth = img?.naturalWidth ?? 0
      const naturalHeight = img?.naturalHeight ?? 0
      return {
        width: rect.width,
        height: rect.height,
        // SAFETY: the node is a rendered div (the cover frame), so clientWidth
        // reads its content box without the measured border.
        contentWidth: (frame as HTMLElement).clientWidth,
        // SAFETY: same rendered-element guarantee as clientWidth above.
        contentHeight: (frame as HTMLElement).clientHeight,
        ratio: rect.width / rect.height,
        objectFit: img ? window.getComputedStyle(img).objectFit : '',
        naturalWidth,
        naturalHeight,
        naturalRatio: naturalWidth / naturalHeight,
        imageWidth: imgRect?.width ?? 0,
        imageHeight: imgRect?.height ?? 0,
        imageLeft: imgRect?.left ?? 0,
        imageRight: imgRect?.right ?? 0,
      }
    })
    return {
      frameCount: frameNodes.length,
      frames,
      strip: stripRect
        ? {
            left: stripRect.left,
            right: stripRect.right,
            top: stripRect.top,
            bottom: stripRect.bottom,
            width: stripRect.width,
            height: stripRect.height,
          }
        : null,
      summaryLeft: summary ? summary.left : null,
      summaryTop: summary ? summary.top : null,
      scrollWidth: document.documentElement.scrollWidth,
      clientWidth: document.documentElement.clientWidth,
      notice: document.body.textContent?.includes('Counts shown are lower bounds') ?? false,
      coverNames: Array.from(
        document.querySelectorAll('[data-testid="creator-cover-strip-cover"] img'),
      ).map((img) => img.getAttribute('alt') ?? ''),
    }
  })
}

function assertUndistortedStrip(page: Page, g: StripGeometry): void {
  expect(g.strip, 'the creator summary must render its cover strip').not.toBeNull()
  expect(g.frameCount, 'three owned covers render in the summary strip').toBe(3)
  expect(g.frames.length).toBe(3)

  // Every compact frame renders at its intended 2:3 geometry (normal rounding).
  for (const [index, frame] of g.frames.entries()) {
    expect(frame.width, `frame ${index} keeps its compact width`).toBeCloseTo(FRAME_WIDTH, 0)
    expect(frame.height, `frame ${index} keeps its 2:3 height`).toBeCloseTo(FRAME_HEIGHT, 0)
    expect(
      frame.ratio,
      `frame ${index} must stay portrait at ~2:3, not stretch to the summary row`,
    ).toBeCloseTo(2 / 3, 2)

    // The artwork is proportionally contained: measured from the rendered
    // document, so a return to the browser's default fill cannot pass.
    expect(frame.objectFit, `frame ${index} artwork must be contained`).toBe('contain')
    // The image element fills the frame's content box and stays inside the
    // frame, so contain can neither crop nor squeeze the artwork.
    expect(frame.imageWidth).toBeCloseTo(frame.contentWidth, 0)
    expect(frame.imageHeight).toBeCloseTo(frame.contentHeight, 0)
    expect(frame.imageLeft).toBeGreaterThanOrEqual(g.strip!.left - 1)
    expect(frame.imageRight).toBeLessThanOrEqual(g.strip!.right + 1)
  }

  // The mixed intrinsic ratios are genuinely exercised, so the containment
  // check above is meaningful for unusually tall and unusually wide art.
  expect(g.frames[0].naturalRatio, 'portrait fixture is 2:3').toBeCloseTo(2 / 3, 2)
  expect(g.frames[1].naturalRatio, 'tall/narrow fixture differs from the frame').toBeCloseTo(1 / 3, 2)
  expect(g.frames[2].naturalRatio, 'wide fixture differs from the frame').toBeCloseTo(3, 2)

  // No horizontal overflow and the strip is not clipped at this width.
  expect(g.scrollWidth, `no horizontal overflow at ${g.clientWidth}px`).toBeLessThanOrEqual(
    g.clientWidth + 1,
  )
  expect(g.strip!.right).toBeLessThanOrEqual(g.clientWidth + 1)
  expect(g.strip!.left).toBeGreaterThanOrEqual(0)
  // The strip never overlaps the summary text column beside it: side by side
  // on the summary grid, or fully above it when the grid stacks.
  if (g.summaryLeft != null && g.summaryTop != null) {
    const sideBySide = Math.abs(g.summaryTop - g.strip!.top) < 4
    if (sideBySide) {
      expect(g.strip!.right, 'the strip does not overlap the summary text').toBeLessThanOrEqual(
        g.summaryLeft + 1,
      )
    } else {
      expect(g.strip!.bottom, 'the stacked strip does not overlap the summary text').toBeLessThanOrEqual(
        g.summaryTop + 1,
      )
    }
  }

  // Accessible labels survive the layout fix.
  expect(g.coverNames).toEqual([
    'Cover for Wolverine #1',
    'Cover for Hellboy #2',
    'Cover for B.P.R.D. #3',
  ])
}

test.describe('Issue #6329: creator summary covers keep their artwork proportions', () => {
  test('the reported desktop viewport renders the three summary covers undistorted', async ({
    authenticatedPage: page,
  }, testInfo) => {
    await page.setViewportSize(DESKTOP_VIEWPORT)
    await installCreatorRoutes(page, { long: true })
    await openCreatorPage(page)

    // The long summary text and the partial-metadata notices are present, so
    // this is the exact hostile layout from the report.
    await expect(page.getByText(/Counts shown are lower bounds/)).toBeVisible()

    const g = await readStripGeometry(page)
    expect(g.notice, 'partial-metadata notices render beside the strip').toBe(true)
    assertUndistortedStrip(page, g)
    // Rendered evidence for the reported desktop width: three undistorted
    // 2:3 frames beside the summary text, with mixed-ratio art contained.
    await page.screenshot({ path: testInfo.outputPath('iss6329-desktop-1760x816.png') })
    await testInfo.attach('iss6329-desktop-1760x816.png', {
      body: await page.screenshot(),
      contentType: 'image/png',
    })
  })

  test('long summary text and metadata notices never change cover geometry', async ({
    authenticatedPage: page,
  }) => {
    await page.setViewportSize(DESKTOP_VIEWPORT)
    await installCreatorRoutes(page, { long: true })
    await openCreatorPage(page)
    const withNotices = await readStripGeometry(page)

    await page.unroute('**/v2/creators/creator*')
    await page.unroute('**/v2/issues/cards')
    await installCreatorRoutes(page, { long: false })
    await page.reload({ waitUntil: 'domcontentloaded' })
    await expect(page.getByTestId('creator-cover-strip')).toBeVisible({ timeout: 20000 })
    await page.waitForFunction(() => {
      const images = Array.from(
        document.querySelectorAll<HTMLImageElement>('[data-testid="creator-cover-strip-cover"] img'),
      )
      return images.length === 3 && images.every((img) => img.complete && img.naturalWidth > 0)
    })
    const shortText = await readStripGeometry(page)

    expect(withNotices.frames.map((frame) => frame.height)).toEqual(
      shortText.frames.map((frame) => frame.height),
    )
    expect(shortText.frames.map((frame) => frame.ratio)).toEqual(
      withNotices.frames.map((frame) => frame.ratio),
    )
    assertUndistortedStrip(page, shortText)
  })

  test('tablet and narrow phone widths keep the strip contained', async ({
    authenticatedPage: page,
  }, testInfo) => {
    await installCreatorRoutes(page, { long: true })
    for (const viewport of [TABLET_VIEWPORT, PHONE_VIEWPORT]) {
      await page.setViewportSize(viewport)
      await page.goto('/creators/creator:2037', { waitUntil: 'domcontentloaded' })
      await expect(page.getByTestId('creator-cover-strip')).toBeVisible({ timeout: 20000 })
      await page.waitForFunction(() => {
        const images = Array.from(
          document.querySelectorAll<HTMLImageElement>(
            '[data-testid="creator-cover-strip-cover"] img',
          ),
        )
        return images.length === 3 && images.every((img) => img.complete && img.naturalWidth > 0)
      })
      const g = await readStripGeometry(page)
      expect(g.clientWidth, 'the viewport actually applied').toBe(viewport.width)
      assertUndistortedStrip(page, g)
      await page.screenshot({ path: testInfo.outputPath(`iss6329-${viewport.width}.png`) })
      await testInfo.attach(`iss6329-${viewport.width}.png`, {
        body: await page.screenshot(),
        contentType: 'image/png',
      })
    }
  })

  test('a missing cover is omitted instead of inventing art beside real covers', async ({
    authenticatedPage: page,
  }) => {
    await page.setViewportSize(DESKTOP_VIEWPORT)
    await page.route('**/v2/creators/creator*', (route) =>
      route.fulfill({ json: creatorPayload({ long: false }) }),
    )
    await page.route('**/v2/issues/cards', (route) =>
      route.fulfill({ json: creatorCards({ thirdCoverMissing: true }) }),
    )
    await page.goto('/creators/creator:2037', { waitUntil: 'domcontentloaded' })
    await expect(page.getByTestId('creator-cover-strip')).toBeVisible({ timeout: 20000 })
    await page.waitForFunction(() => {
      const images = Array.from(
        document.querySelectorAll<HTMLImageElement>('[data-testid="creator-cover-strip-cover"] img'),
      )
      return images.length === 2 && images.every((img) => img.complete && img.naturalWidth > 0)
    })

    // The missing-cover fallback never fabricates art or a broken frame: only
    // the two real covers render, at their intended geometry.
    const g = await readStripGeometry(page)
    expect(g.frameCount).toBe(2)
    expect(g.coverNames).toEqual(['Cover for Wolverine #1', 'Cover for Hellboy #2'])
    expect(g.frames[0].ratio).toBeCloseTo(2 / 3, 2)
    expect(g.frames[1].ratio).toBeCloseTo(2 / 3, 2)
    expect(g.frames[0].objectFit).toBe('contain')
    expect(g.frames[1].objectFit).toBe('contain')
    expect(g.scrollWidth).toBeLessThanOrEqual(g.clientWidth + 1)
  })
})