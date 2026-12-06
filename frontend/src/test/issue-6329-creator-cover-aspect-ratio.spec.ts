import { deflateSync, inflateSync } from 'node:zlib'
import { pngDataUrl, type Raster, type Rgb } from './pngFixture'
import { join } from 'node:path'
import { expect, type Page, type Route } from '@playwright/test'
import { test } from './fixtures'

const DESKTOP_VIEWPORT = { width: 1760, height: 816 } // the reported viewport
const TABLET_VIEWPORT = { width: 834, height: 1112 }
const PHONE_VIEWPORT = { width: 390, height: 844 }

const EVIDENCE_DIR = join(process.cwd(), 'test-results', 'iss6329')

/** Frame geometry of the compact shared cover: Tailwind `w-12`, 2:3 frame. */
const FRAME_WIDTH = 48
const FRAME_HEIGHT = 72

type Ratio = 'portrait' | 'tall' | 'wide'

/** Deterministic local artwork. No provider request is ever made. */
const ARTWORK: Record<Ratio, { width: number; height: number; color: string }> = {
  portrait: { width: 120, height: 180, color: '#1F7A8C' },
  tall: { width: 90, height: 300, color: '#8C2F39' },
  wide: { width: 320, height: 140, color: '#2F5D8C' },
}

/**
 * Raster fixtures, built here rather than checked in. A real PNG is required
 * for the pixel probes to be decisive: an SVG keeps its own `preserveAspectRatio`
 * inside the viewport, so it re-centres its artwork even when the host applies
 * `object-fit: fill`, which would hide the exact distortion this issue reports.
 */
function coverDataUrl(ratio: Ratio): string {
  return pngDataUrl(hexToRgb(ARTWORK[ratio].color), ARTWORK[ratio].width, ARTWORK[ratio].height)
}


/** An unreachable cover URL: the image fails and the fallback must appear. */
const BROKEN_COVER = '/covers/unreachable-cover-art.png'

/** Which issue card each summary slot renders, in strip order. */
const STRIP_ISSUES: Array<{ issueId: number; title: string; number: string; ratio: Ratio }> = [
  { issueId: 11, title: 'Wolverine', number: '1', ratio: 'portrait' },
  { issueId: 14, title: 'B.P.R.D.', number: '4', ratio: 'tall' },
  { issueId: 13, title: 'Hellboy', number: '3', ratio: 'wide' },
]

const COVERAGE = {
  rated_issues_total: 1,
  rated_issues_with_creator_metadata: 1,
  ratings_complete: true,
  read_unrated_issues_total: 1,
  read_unrated_issues_with_creator_metadata: 1,
  read_unrated_complete: true,
  unread_issues_total: 1,
  unread_issues_with_creator_metadata: 1,
  upcoming_complete: true,
}

/** Creator detail payload; `partialNotes` makes the summary column tall. */
function creatorPayload(partialNotes: boolean) {
  const coverage = partialNotes
    ? {
        ...COVERAGE,
        ratings_complete: false,
        read_unrated_complete: false,
        upcoming_complete: false,
      }
    : COVERAGE

  return {
    summary: {
      canonical_creator_key: 'creator:2037',
      display_name: partialNotes
        ? 'Mark Chiarello, whose full credited name is long enough to wrap across several lines even on a narrow phone'
        : 'Mark Chiarello',
      normalized_roles: ['artist', 'editor', 'penciler'],
      average_rating: 4.8,
      ratings_count: 1,
      read_unrated_count: 1,
      upcoming_count: 1,
    },
    coverage,
    role_stats: [
      { role: 'artist', issue_count: 4, rated_issue_count: 1, average_rating: 4.8 },
      { role: 'penciler', issue_count: 2, rated_issue_count: 0, average_rating: null },
    ],
    rated_issues: [
      {
        issue_id: 11,
        issue_number: '1',
        thread_id: 1,
        thread_title: partialNotes
          ? 'Wolverine, a series whose full title is long enough to wrap onto a second line'
          : 'Wolverine',
        status: 'read',
        roles: ['penciler'],
        effective_rating: 5,
        rating_timestamp: '2026-01-02T00:00:00Z',
        sort_key: '11',
      },
    ],
    read_unrated_issues: [
      {
        issue_id: 13,
        issue_number: '3',
        thread_id: 2,
        thread_title: 'Hellboy',
        status: 'read',
        roles: ['artist'],
        effective_rating: null,
        rating_timestamp: null,
        sort_key: '13',
      },
    ],
    upcoming_issues: [
      {
        issue_id: 14,
        issue_number: '4',
        thread_id: 3,
        thread_title: 'B.P.R.D.',
        status: 'unread',
        roles: ['artist'],
        effective_rating: null,
        rating_timestamp: null,
        sort_key: '0000001:0000004:14',
      },
    ],
    // Highlighted issue thumbnails also render the shared cover.
    insights: {
      min_series_sample: 3,
      series_sample_met: false,
      series_message: null,
      excluded_incomplete_series_count: 0,
      individual_issue_limit: 6,
      individual_issues_combined: true,
      strongest_series: null,
      weakest_series: null,
      most_rated_series: null,
      highest_rated_issues: [
        {
          issue_id: 11,
          issue_number: '1',
          thread_id: 1,
          thread_title: 'Wolverine',
          status: 'read',
          roles: ['penciler'],
          effective_rating: 5,
          rating_timestamp: '2026-01-02T00:00:00Z',
          sort_key: '11',
        },
      ],
      lowest_rated_issues: [],
    },
    series_groups: [],
    series_groups_total: 0,
    series_groups_complete: true,
    headline_roles: ['artist', 'penciler'],
    rating_distribution: null,
    next_cursor: null,
  }
}

function issueCard(
  issue: (typeof STRIP_ISSUES)[number],
  coverUrl: string = coverDataUrl(issue.ratio),
) {
  return {
    issue_id: issue.issueId,
    thread_id: issue.issueId,
    thread_title: issue.title,
    issue_number: issue.number,
    status: issue.issueId === 14 ? 'unread' : 'read',
    rating: issue.issueId === 11 ? 5 : null,
    mapping_state: 'confirmed',
    has_confirmed_identity: true,
    comicvine_issue_id: '4000-1',
    cover_image_url: coverUrl,
  }
}

interface FixtureOptions {
  partialNotes: boolean
  brokenCover: boolean
}

async function installFixtures(page: Page, options: FixtureOptions): Promise<void> {
  await page.addInitScript(() => {
    localStorage.setItem('auth_token', 'qa-token')
    // SAFETY: the API client reads this explicit test token slot on Window.
    const tokenHost = window as Window & { __COMIC_PILE_ACCESS_TOKEN?: string }
    tokenHost.__COMIC_PILE_ACCESS_TOKEN = 'qa-token'
  })

  const cards = STRIP_ISSUES.map((issue) =>
    issueCard(issue, options.brokenCover && issue.issueId === 14 ? BROKEN_COVER : coverDataUrl(issue.ratio)),
  )

  // Broad handlers first, the narrow one last: Playwright matches newest first.
  await page.route('**/api/v2/**', (route: Route) => route.fulfill({ json: {} }))
  await page.route('**/api/v2/auth/me', (route: Route) =>
    route.fulfill({
      json: { id: 1, username: 'qa-reader', email: 'qa@example.com', is_admin: false },
    }),
  )
  await page.route('**/api/v2/issues/cards', (route: Route) =>
    route.fulfill({ json: { items: cards } }),
  )
  if (options.brokenCover) {
    await page.route(`**${BROKEN_COVER}`, (route: Route) => route.fulfill({ status: 404, body: 'gone' }))
  }
  await page.route('**/api/v2/creators/**', (route: Route) =>
    route.fulfill({ json: creatorPayload(options.partialNotes) }),
  )
}

async function openCreatorPage(page: Page): Promise<void> {
  await page.goto('/creators/creator%3A2037', { waitUntil: 'domcontentloaded' })
  await expect(page.getByRole('heading', { name: /Mark Chiarello/ })).toBeVisible({
    timeout: 20000,
  })
}

/** Wait until every summary cover has settled: painted, or failed to load. */
async function waitForCoverSettled(page: Page, paintedCount: number): Promise<void> {
  await page.waitForFunction(
    (expectedPainted: number) => {
      const frames = Array.from(
        document.querySelectorAll('[data-testid="creator-cover-strip-cover"]'),
      )
      if (frames.length === 0) return false
      const painted = frames.filter((frame) => {
        const img = frame.querySelector('img')
        return img instanceof HTMLImageElement && img.complete && img.naturalWidth > 0
      }).length
      const failed = frames.filter(
        (frame) => frame.querySelector('[data-testid="creator-cover-strip-placeholder"]') != null,
      ).length
      return painted === expectedPainted && painted + failed === frames.length
    },
    paintedCount,
  )
}

interface FrameMeasurement {
  intrinsicRatio: number
  frameRatio: number
  width: number
  height: number
  objectFit: string
  sourceUrl: string
  hasImage: boolean
  stripLeft: number
  stripRight: number
}

async function measureStrip(page: Page): Promise<FrameMeasurement[]> {
  return page.evaluate(() => {
    const strip = document.querySelector('[data-testid="creator-cover-strip"]')
    if (!strip) throw new Error('creator cover strip is missing')
    const stripBox = strip.getBoundingClientRect()
    return Array.from(
      strip.querySelectorAll('[data-testid="creator-cover-strip-cover"]'),
    ).map((frame) => {
      const box = frame.getBoundingClientRect()
      const img = frame.querySelector('img')
      const isImg = img instanceof HTMLImageElement
      return {
        intrinsicRatio: isImg && img.naturalHeight > 0 ? img.naturalWidth / img.naturalHeight : 0,
        frameRatio: box.width / box.height,
        width: box.width,
        height: box.height,
        objectFit: isImg ? getComputedStyle(img).objectFit : '',
        sourceUrl: isImg ? img.currentSrc || img.src : '',
        hasImage: isImg,
        stripLeft: stripBox.left,
        stripRight: stripBox.right,
      }
    })
  })
}

async function expectNoPageOverflow(page: Page): Promise<void> {
  const overflow = await page.evaluate(() => {
    const doc = document.scrollingElement ?? document.documentElement
    const strip = document.querySelector('[data-testid="creator-cover-strip"]')
    return {
      scrollWidth: doc.scrollWidth,
      clientWidth: doc.clientWidth,
      stripScrollWidth: strip?.scrollWidth ?? 0,
      stripClientWidth: strip?.clientWidth ?? 0,
    }
  })
  // Horizontal scrolling is not an acceptable fallback for this content.
  expect(overflow.scrollWidth).toBeLessThanOrEqual(overflow.clientWidth + 1)
  // The strip must not clip its own children either.
  expect(overflow.stripScrollWidth).toBeLessThanOrEqual(overflow.stripClientWidth + 1)
}

/**
 * Assert the strip's frames keep 2:3 and, where artwork is present, that the
 * browser applies a contain fit instead of the default `fill`.
 */
async function expectContainedStrip(page: Page): Promise<void> {
  await expectNoPageOverflow(page)

  const frames = await measureStrip(page)
  expect(frames).toHaveLength(3)

  for (const [index, frame] of frames.entries()) {
    // The reported defect: the row height pushed the frames out of 2:3. The
    // frame geometry holds whether or not its artwork loaded.
    expect(
      Math.abs(frame.width - FRAME_WIDTH),
      `frame ${index} width was ${frame.width}`,
    ).toBeLessThanOrEqual(0.75)
    expect(
      Math.abs(frame.height - FRAME_HEIGHT),
      `frame ${index} height was ${frame.height}`,
    ).toBeLessThanOrEqual(0.75)
    expect(
      Math.abs(frame.frameRatio - 2 / 3),
      `frame ${index} ratio was ${frame.frameRatio}`,
    ).toBeLessThanOrEqual(0.01)
    if (!frame.hasImage) continue
    // The browser must actually apply a contain fit, not the default `fill`.
    expect(frame.objectFit, `frame ${index} object-fit`).toBe('contain')
    // Local fixture artwork, never a provider URL.
    expect(frame.sourceUrl.startsWith('data:image/png;base64,')).toBe(true)
  }

  // A frame stretched by the strip would disagree with its siblings.
  expect(new Set(frames.map((frame) => Math.round(frame.height * 100))).size).toBe(1)
  // The painted covers must survive the geometry check.
  expect(frames.filter((frame) => frame.hasImage).length).toBeGreaterThanOrEqual(2)

  // The strip stays inside the viewport.
  const viewport = page.viewportSize()!
  for (const frame of frames) {
    expect(frame.stripLeft).toBeGreaterThanOrEqual(-1)
    expect(frame.stripRight).toBeLessThanOrEqual(viewport.width + 1)
  }
}

/* ------------------------------------------------------------------ *
 * Minimal PNG reader, so the spec can prove how the browser actually
 * painted each cover instead of trusting a class name. Playwright
 * screenshots are 8-bit, non-interlaced PNGs.
 * ------------------------------------------------------------------ */

  })
}

test.describe('Issue #6329: creator summary covers keep their proportions', () => {
  test('summary covers stay 2:3 and undistorted while the summary text wraps', async ({ page }) => {
    await installFixtures(page, { partialNotes: false, brokenCover: false })
    await page.setViewportSize(DESKTOP_VIEWPORT)
    await openCreatorPage(page)
    await waitForCoverSettled(page, 3)

    await expect(page.getByRole('note')).toHaveCount(0)
    const shortText = await measureSummaryHeight(page)
    await expectContainedStrip(page)
    await page.screenshot({
      path: join(EVIDENCE_DIR, 'creator-summary-covers-1760x816.png'),
    })

    // Re-render with the long summary copy. The reported defect was that extra
    // text height was absorbed by the cover frames.
    await installFixtures(page, { partialNotes: true, brokenCover: false })
    await page.reload({ waitUntil: 'domcontentloaded' })
    await expect(page.getByRole('note').first()).toContainText(
      'lower bounds, not exhaustive totals',
    )
    await waitForCoverSettled(page, 3)

    const longText = await measureSummaryHeight(page)
    // The fixture really did produce a taller summary column.
    expect(longText).toBeGreaterThan(shortText)

    // ...and the frames did not follow it.
    const frames = await measureStrip(page)
    expect(frames).toHaveLength(3)
    for (const [index, frame] of frames.entries()) {
      expect(Math.abs(frame.width - FRAME_WIDTH), `width ${frame.width}`).toBeLessThanOrEqual(
        0.75,
      )
      expect(Math.abs(frame.height - FRAME_HEIGHT), `height ${frame.height}`).toBeLessThanOrEqual(
        0.75,
      )
      expect(frame.objectFit).toBe('contain')
    }
    await expectNoPageOverflow(page)
  })

  test('each intrinsic ratio keeps its own proportions inside the frame', async ({ page }) => {
    await installFixtures(page, { partialNotes: false, brokenCover: false })
    await page.setViewportSize(DESKTOP_VIEWPORT)
    await openCreatorPage(page)
    await waitForCoverSettled(page, 3)

    const frames = await measureStrip(page)
    expect(frames).toHaveLength(3)
    // The three fixtures really do carry three different intrinsic ratios.
    const intrinsicRatios = frames.map((frame) => Number(frame.intrinsicRatio.toFixed(4)))
    expect(new Set(intrinsicRatios).size).toBe(3)

    const frameHandles = await page
      .locator('[data-testid="creator-cover-strip-cover"]')
      .elementHandles()
    const backgroundHex = await page.evaluate(() => {
      const frame = document.querySelector('[data-testid="creator-cover-strip-cover"]')
      return frame ? getComputedStyle(frame).backgroundColor : ''
    })
    const backgroundRgb = hexToRgb(rgbToHex(backgroundHex))

    let letterboxProbes = 0

    for (const [index, measurement] of frames.entries()) {
      const raster = decodePng(await frameHandles[index].screenshot({ animations: 'disabled' }))
      // Map frame coordinates onto raster pixels so a device pixel ratio other
      // than 1 cannot silently skew the probe.
      const toRasterX = (x: number) =>
        Math.min(raster.width - 1, Math.max(0, Math.round((x / measurement.width) * raster.width)))
      const toRasterY = (y: number) =>
        Math.min(raster.height - 1, Math.max(0, Math.round((y / measurement.height) * raster.height)))

      // Where `object-fit: contain` places this image inside the 2:3 frame.
      const art = ARTWORK[STRIP_ISSUES[index].ratio]
      const drawnScale = Math.min(measurement.width / art.width, measurement.height / art.height)
      const drawnWidth = art.width * drawnScale
      const drawnHeight = art.height * drawnScale
      const contentLeft = (measurement.width - drawnWidth) / 2
      const contentTop = (measurement.height - drawnHeight) / 2

      // Probe the centre of the artwork: it must be the fixture's own colour,
      // proving the whole artwork is visible and nothing is cropped away.
      const centre = pixelAt(
        raster,
        toRasterX(measurement.width / 2),
        toRasterY(measurement.height / 2),
      )
      expect(
        isColorNear(centre, hexToRgb(art.color), 20),
        `cover ${index} centre pixel ${centre.join(',')} should be the artwork ${art.color}`,
      ).toBe(true)

      // Probe the centre of each letterbox band. `object-fit: fill` would paint
      // the artwork there too; only a real contain fit leaves the frame
      // background showing through the themed empty space.
      const probes: Array<{ x: number; y: number }> = []
      if (contentTop > 3) probes.push({ x: measurement.width / 2, y: contentTop / 2 })
      if (contentLeft > 3) probes.push({ x: contentLeft / 2, y: measurement.height / 2 })
      for (const probe of probes) {
        letterboxProbes += 1
        const sampled = pixelAt(raster, toRasterX(probe.x), toRasterY(probe.y))
        expect(
          isColorNear(sampled, backgroundRgb, 20),
          `cover ${index} letterbox pixel ${sampled.join(',')} should be the frame ` +
            `background ${backgroundRgb.join(',')}`,
        ).toBe(true)
      }
    }

    // At least one fixture must exercise a genuine letterbox band, otherwise
    // this test has not actually proven that fitting is happening.
    expect(letterboxProbes).toBeGreaterThan(0)
  })

  test('tablet and narrow phone widths contain the strip without overflow', async ({ page }) => {
    await installFixtures(page, { partialNotes: true, brokenCover: false })
    for (const viewport of [TABLET_VIEWPORT, PHONE_VIEWPORT]) {
      await page.setViewportSize(viewport)
      await openCreatorPage(page)
      await waitForCoverSettled(page, 3)
      await expectContainedStrip(page)

      // The summary layout still stacks and stays readable: the strip sits
      // inside the summary panel and never escapes the viewport.
      const boxes = await page.evaluate(() => {
        const strip = document.querySelector('[data-testid="creator-cover-strip"]')
        const summary = document.querySelector('section[aria-labelledby="creator-summary-heading"]')
        const heading = document.querySelector('h1')
        return {
          stripTop: strip?.getBoundingClientRect().top ?? -1,
          stripLeft: strip?.getBoundingClientRect().left ?? -1,
          stripRight: strip?.getBoundingClientRect().right ?? -1,
          summaryBottom: summary?.getBoundingClientRect().bottom ?? -1,
          headingBottom: heading?.getBoundingClientRect().bottom ?? -1,
          viewportWidth: window.innerWidth,
        }
      })
      expect(boxes.stripTop).toBeGreaterThan(boxes.headingBottom - 1)
      expect(boxes.stripLeft).toBeGreaterThanOrEqual(-1)
      expect(boxes.stripLeft + 3 * FRAME_WIDTH).toBeLessThanOrEqual(boxes.viewportWidth + 1)
      expect(boxes.stripRight).toBeLessThanOrEqual(boxes.viewportWidth + 1)
      expect(boxes.summaryBottom).toBeGreaterThan(boxes.stripTop)
    }
    await page.screenshot({
      path: join(EVIDENCE_DIR, 'creator-summary-covers-390x844.png'),
    })
  })

  test('surrounding thumbnails, actions and the missing-cover fallback survive', async ({
    page,
    allowExpectedBrowserFailures,
  }) => {
    // This test deliberately points one cover at an unreachable URL so the
    // missing-cover fallback is exercised; the 404 it logs is expected.
    allowExpectedBrowserFailures.allow({
      category: 'console',
      message: 'Failed to load resource: the server responded with a status of 404 (Not Found)',
    })
    await installFixtures(page, { partialNotes: false, brokenCover: true })
    await page.setViewportSize(DESKTOP_VIEWPORT)
    await openCreatorPage(page)
    // Two local covers paint; the third fails and falls back.
    await waitForCoverSettled(page, 2)

    // The frame itself keeps its geometry; only its artwork is replaced.
    const brokenFrame = page.getByTestId('creator-cover-strip-cover').nth(1)
    await expect(brokenFrame).toBeVisible()
    expect(await brokenFrame.evaluate((node) => node.textContent)).toContain('No cover')

    // The failed cover falls back to the named placeholder, not an empty frame.
    await expect(
      page.getByTestId('creator-cover-strip-placeholder').first(),
    ).toHaveAttribute('aria-label', 'No cover for B.P.R.D. #4')

    // Rated, read-unrated, upcoming and highlighted rows still show their
    // shared cover with an accessible name.
    for (const name of ['Cover for Wolverine #1', 'Cover for Hellboy #3']) {
      await expect(page.getByRole('img', { name }).first()).toBeVisible()
    }
    // The named thread links and the issue row actions are intact.
    await expect(
      page.getByRole('link', { name: 'Open Wolverine #1 in its thread' }).first(),
    ).toBeVisible()
    await expect(
      page.getByRole('button', { name: /Reading and mapping actions for Wolverine #1/ }).first(),
    ).toBeVisible()

    // The strip keeps its geometry with the placeholder present.
    await expectContainedStrip(page)
    await expectNoPageOverflow(page)
  })
})