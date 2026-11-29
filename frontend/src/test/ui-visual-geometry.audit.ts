import { readFileSync } from 'node:fs'
import { mkdir, rm, writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import type { Locator, Page, Route } from '@playwright/test'
import type { components } from '../generated/openapi'
import { expect, test } from './fixtures'
import {
  captureRenderedAudit,
  type AuditPageResult,
  type AuditReport,
  type AuditViewport,
  writeAuditReport,
} from './ui-audit/harness'
import {
  AUDIT_FIXED_NOW,
  AUDIT_FIXED_USERNAME,
  stabilizeAuditApiPayload,
} from './ui-audit/stabilize'
import { createThread, gotoRollPage, waitForRollPageReady } from './helpers'
import {
  assertPopulatedCoverBoardGeometry,
  assertRollCockpitGeometry,
  installSyntheticSafeArea,
  resolveExactHeadSha,
} from './rollCockpitGeometry'

const OUTPUT_DIRECTORY = join(process.cwd(), 'test-results', 'ui-audit')
const SCREENSHOT_DIRECTORY = join(OUTPUT_DIRECTORY, 'screenshots')
const results: AuditPageResult[] = []

const VIEWPORTS: AuditViewport[] = [
  { name: 'phone', width: 390, height: 844 },
  { name: 'tablet', width: 820, height: 1180 },
  { name: 'desktop', width: 1280, height: 900 },
  { name: 'wide-desktop', width: 1920, height: 1080 },
]

/**
 * Locally generated, provider-free cover artwork for the populated Roll
 * fixture. The URL is deliberately on an invalid host: the browser request is
 * intercepted below, so the audit never contacts a real image provider.
 */
const COVER_ART_ORIGIN = 'https://comicpile.invalid/audit-art'
const COVER_ART_WIDTH = 200
const COVER_ART_HEIGHT = 300
/** One of the six mapped faces intentionally keeps the NO COVER fallback. */
const MISSING_ART_TITLE = 'Gallery Five'
const MOBILE_BREAKPOINT = 768

/**
 * The pre-#6027 layout constraints, re-applied over the exact-head bundle so a
 * matched baseline can be rendered in the same authenticated browser session.
 * No authenticated production base build is available to a CI worker, so the
 * baseline is explicitly labeled as a reproduced base layout, not a deployed
 * base screenshot. These declarations are the ones removed by this PR.
 */
const BASE_ROLL_LAYOUT_CSS = `
  [data-app-shell-ready][data-roll-shell] > main {
    display: block !important;
    min-height: 100vh !important;
    padding-bottom: calc(var(--mobile-nav-height) + 5rem) !important;
  }
  .roll-cockpit { min-height: 100vh !important; }
  .roll-header-layout { display: flex !important; flex-wrap: wrap !important; }
  .roll-header-controls { width: 100% !important; flex-wrap: wrap !important; }
  .roll-pool-layout { min-height: 300px !important; padding-bottom: 5rem !important; }
  .roll-populated-pool { display: block !important; flex: none !important; }
  .roll-mobile-gallery-wrap { flex: none !important; }
  .roll-gallery { flex: none !important; min-height: 0 !important; }
  .roll-gallery-track { flex: none !important; height: auto !important; }
  .roll-gallery-cover { top: 0 !important; }
  .roll-gallery-title { display: none !important; }
`

type Scenario = {
  name: string
  route: string
  checkBlankRegions: boolean
  prepare?: (page: Page) => Promise<void>
  afterCapture?: (page: Page) => Promise<void>
}

/** Generated cards contract: the fixture rewrites cover URLs but keeps its shape. */
type IssueCardsPayload = components['schemas']['IssueCardsResponse']

/** Parsed GitHub event fields used only for audit provenance metadata. */
type GithubEventPayload = {
  pull_request?: { base?: { sha?: string } }
}

/** IHDR dimensions read from a captured PNG before evidence is written. */
type PngDimensions = { width: number; height: number }

async function stabilizeApiRoute(route: Route): Promise<void> {
  const response = await route.fetch()
  const contentType = response.headers()['content-type'] ?? ''
  if (!contentType.includes('application/json')) {
    await route.fulfill({ response })
    return
  }

  const pathname = new URL(route.request().url()).pathname
  const payload = await response.json()
  await route.fulfill({
    response,
    json: stabilizeAuditApiPayload(pathname, payload),
  })
}

async function installStableAuditResponses(page: Page): Promise<void> {
  await page.route('**/api/v2/auth/me', stabilizeApiRoute)
  await page.route(/\/api\/v2\/activity(?:\?.*)?$/, stabilizeApiRoute)
  await page.route(/\/api\/v1\/sessions\/(?:current\/)?(?:\?.*)?$/, stabilizeApiRoute)
}

async function waitForApplicationState(page: Page, viewport: AuditViewport): Promise<void> {
  await page.locator('[data-app-shell-ready]').waitFor({ state: 'visible' })
  await expect(page.getByText('Loading page...', { exact: true })).toBeHidden()
  await expect(page.locator('main')).toBeVisible()
  if (viewport.width >= 768) {
    // The identity renders as the full username span in the expanded sidebar
    // and as the titled avatar in the collapsed rail (issue #2285). Either
    // visible form means the authenticated shell finished rendering.
    await expect(
      page.getByText(AUDIT_FIXED_USERNAME, { exact: true }).or(page.getByTitle(AUDIT_FIXED_USERNAME)),
    ).toBeVisible()
  }
  await page.evaluate(async () => {
    await document.fonts.ready
    await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()))
    await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()))
  })
}

async function openManualPicker(page: Page): Promise<void> {
  await page.getByRole('button', { name: 'Pick manually' }).click()
  await expect(page.getByRole('dialog', { name: 'Pick manually' })).toBeVisible()
}

async function enterDeterministicRatingState(page: Page): Promise<void> {
  // The Roll rating workspace belongs exclusively to an actual random offer.
  // Pick manually now opens the shared direct issue card, not that workspace.
  await page.getByRole('button', { name: 'Roll the dice' }).click()
  await expect(page.getByTestId('rating-pillars-grid')).toBeVisible({ timeout: 30000 })
  await expect(page.getByTestId('rating-actions')).toBeVisible()
  await page.locator('#rating-input').fill('4')
}

type RollArtworkFixture = {
  /** Exact URL (or null for the retained missing-art face) expected per candidate. */
  coverUrlByThreadId: Map<number, string | null>
  missingArtTitle: string
}

function deterministicCoverSvg(issueId: number): string {
  return [
    `<svg xmlns="http://www.w3.org/2000/svg" width="${COVER_ART_WIDTH}" height="${COVER_ART_HEIGHT}" viewBox="0 0 ${COVER_ART_WIDTH} ${COVER_ART_HEIGHT}">`,
    '<rect width="100%" height="100%" fill="#20242D"/>',
    '<rect x="8" y="8" width="184" height="284" fill="#9CDBE9"/>',
    `<text x="100" y="170" text-anchor="middle" font-family="sans-serif" font-size="42" font-weight="bold" fill="#111111">#${issueId}</text>`,
    '</svg>',
  ].join('')
}

/**
 * Give the shared card projection deterministic, locally served artwork. The
 * real card data, mapping state and identity are untouched; only the CDN URL
 * string is replaced, and the image request is fulfilled from a fixture so the
 * audit never calls an external provider. One titled candidate keeps a null URL
 * to retain NO COVER fallback coverage.
 */
async function installDeterministicRollArtwork(page: Page): Promise<RollArtworkFixture> {
  const coverUrlByThreadId = new Map<number, string | null>()
  await page.route('**/api/v2/issues/cards', async (route) => {
    const response = await route.fetch()
    const contentType = response.headers()['content-type'] ?? ''
    if (!contentType.includes('application/json')) {
      await route.fulfill({ response })
      return
    }
    // SAFETY: this route is the generated /api/v2/issues/cards response; only
    // its known card fields are rewritten before the fixture fulfills it.
    const payload = await response.json() as IssueCardsPayload
    const items = Array.isArray(payload.items) ? payload.items : []
    const rewritten = items.map((item) => {
      const issueId = Number(item.issue_id)
      const threadId = Number(item.thread_id)
      const missingArt = item.thread_title === MISSING_ART_TITLE
      const coverUrl = missingArt || !Number.isInteger(issueId)
        ? null
        : `${COVER_ART_ORIGIN}/${issueId}.svg`
      if (Number.isInteger(threadId)) coverUrlByThreadId.set(threadId, coverUrl)
      return { ...item, cover_image_url: coverUrl }
    })
    await route.fulfill({ response, json: { ...payload, items: rewritten } })
  })
  await page.route(`${COVER_ART_ORIGIN}/*.svg`, async (route) => {
    // A short deterministic delay exercises the delayed-load path before the
    // assertions wait for naturalWidth/naturalHeight below.
    await new Promise<void>((resolve) => setTimeout(resolve, 60))
    const filename = new URL(route.request().url()).pathname.split('/').pop() ?? ''
    const issueId = Number(filename.replace(/\.svg$/, ''))
    await route.fulfill({
      status: 200,
      contentType: 'image/svg+xml',
      body: deterministicCoverSvg(issueId),
    })
  })
  return { coverUrlByThreadId, missingArtTitle: MISSING_ART_TITLE }
}

/** Assert loaded artwork, the retained fallback and exact candidate identity. */
async function assertDeterministicRollArtwork(
  gallery: Locator,
  fixture: RollArtworkFixture,
): Promise<void> {
  const faces = gallery.locator('[data-roll-face]')
  const faceIds = await faces.evaluateAll((nodes) =>
    nodes.map((node) => Number(node.getAttribute('data-roll-thread-id'))))
  expect(faceIds).toHaveLength(6)
  expect(new Set(faceIds).size).toBe(6)
  expect(faceIds.every((id) => fixture.coverUrlByThreadId.has(id))).toBe(true)

  let fallbackFaces = 0
  for (const threadId of faceIds) {
    const face = gallery.locator(`[data-roll-thread-id="${threadId}"]`)
    const expectedUrl = fixture.coverUrlByThreadId.get(threadId) ?? null
    const image = face.locator('img.roll-cover-art')
    const placeholder = face.getByTestId('comic-issue-cover-placeholder')
    if (expectedUrl == null) {
      fallbackFaces += 1
      const painted = await face.evaluate(
        (node) => window.getComputedStyle(node).visibility !== 'hidden',
      )
      if (painted) await expect(placeholder).toBeVisible()
      else await expect(placeholder).toHaveCount(1)
      await expect(image).toHaveCount(0)
      expect(await face.getAttribute('aria-label')).toContain(fixture.missingArtTitle)
      continue
    }
    await expect(placeholder).toHaveCount(0)
    await expect(image).toHaveAttribute('src', expectedUrl)
    const painted = await face.evaluate(
      (node) => window.getComputedStyle(node).visibility !== 'hidden',
    )
    if (painted) {
      await expect.poll(() => image.evaluate((node, size) => {
        // SAFETY: the locator matches img.roll-cover-art, so evaluate's generic
        // Element is the HTMLImageElement whose intrinsic size is asserted.
        const img = node as HTMLImageElement
        return img.complete && img.naturalWidth === size.width
          && img.naturalHeight === size.height
      }, { width: COVER_ART_WIDTH, height: COVER_ART_HEIGHT })).toBe(true)
    }
  }
  expect(fallbackFaces).toBe(1)

  const initialActiveId = await gallery.locator('.roll-cover-center').getAttribute('data-roll-thread-id')
  const activeImage = gallery.locator('.roll-cover-center img.roll-cover-art')
  await expect(activeImage).toBeVisible()
  const activeBox = await activeImage.boundingBox()
  expect(activeBox && activeBox.width > 0 && activeBox.height > 0).toBe(true)
  const activeLabel = await gallery.locator('.roll-cover-center').getAttribute('aria-label') ?? ''
  const candidateTitle = activeLabel.replace(/^Die face \d+:\s*/, '').split(',')[0].trim()
  expect(candidateTitle.length).toBeGreaterThan(0)
  expect(await activeImage.getAttribute('alt')).toContain(candidateTitle)

  // Bring the retained fallback into the center and prove it is painted, then
  // advance once so the captured state shows real artwork again.
  const missingThreadId = faceIds.find((id) => fixture.coverUrlByThreadId.get(id) == null)
  expect(missingThreadId).toBeDefined()
  const next = gallery.getByRole('button', { name: 'Next comic' })
  for (let step = 0; step < faceIds.length; step += 1) {
    const activeId = await gallery.locator('.roll-cover-center').getAttribute('data-roll-thread-id')
    if (Number(activeId) === missingThreadId) break
    await next.click()
  }
  await expect(
    gallery.locator('.roll-cover-center').getByTestId('comic-issue-cover-placeholder'),
  ).toBeVisible()
  for (let step = 0; step < faceIds.length; step += 1) {
    const activeId = await gallery.locator('.roll-cover-center').getAttribute('data-roll-thread-id')
    if (activeId === initialActiveId) break
    await next.click()
  }
}

async function settleRender(page: Page): Promise<void> {
  await page.evaluate(async () => {
    await document.fonts.ready
    await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()))
    await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()))
  })
}

function pngDimensions(png: Buffer): PngDimensions {
  if (png.subarray(0, 8).toString('hex') !== '89504e470d0a1a0a') {
    throw new Error('Roll cockpit evidence must be a PNG screenshot')
  }
  return { width: png.readUInt32BE(16), height: png.readUInt32BE(20) }
}

function resolveBaseSha(): string {
  const explicit = process.env.PR_BASE_SHA ?? process.env.FACTORY_BASE_SHA
  if (explicit) return explicit
  const eventPath = process.env.GITHUB_EVENT_PATH
  if (eventPath) {
    try {
      // SAFETY: GITHUB_EVENT_PATH holds the pull_request event JSON; this
      // audit reads only its base.sha string to label the rendered evidence.
      const payload = JSON.parse(readFileSync(eventPath, 'utf8')) as GithubEventPayload
      const base = payload.pull_request?.base?.sha
      if (base) return base
    } catch {
      // Local runs have no GitHub event payload.
    }
  }
  return 'unknown'
}

type RollComparisonMetrics = {
  viewport: { width: number; height: number }
  document: { scrollWidth: number; scrollHeight: number }
  gallery: { x: number; y: number; width: number; height: number } | null
  board: { x: number; y: number; width: number; height: number } | null
  cover: { x: number; y: number; width: number; height: number } | null
  nav: { x: number; y: number; width: number; height: number } | null
  coverAboveNav: boolean
}

async function readRollComparisonMetrics(page: Page): Promise<RollComparisonMetrics> {
  return page.evaluate(() => {
    const rectOf = (selector: string) => {
      const element = document.querySelector(selector)
      if (element == null) return null
      const rect = element.getBoundingClientRect()
      return { x: rect.x, y: rect.y, width: rect.width, height: rect.height }
    }
    const cover = rectOf('.roll-cover-center') ?? rectOf('[data-testid="roll-pool-cover"]')
    const nav = rectOf('[aria-label="Mobile navigation"]')
    return {
      viewport: { width: window.innerWidth, height: window.innerHeight },
      document: {
        scrollWidth: (document.getElementById('root') ?? document.scrollingElement ?? document.documentElement).scrollWidth,
        scrollHeight: (document.getElementById('root') ?? document.scrollingElement ?? document.documentElement).scrollHeight,
      },
      gallery: rectOf('[data-testid="roll-mobile-gallery"]'),
      board: rectOf('[data-testid="roll-cover-board"]'),
      cover,
      nav,
      coverAboveNav: !!cover && (nav ? cover.y + cover.height <= nav.y + 1
        : cover.y + cover.height <= window.innerHeight + 1),
    }
  })
}

/**
 * Issue #6027: populated Roll geometry and interaction evidence for the
 * CI-matched audit. This runs inside the existing viewport audit test so it
 * reuses that fixture; a separate audit test would need another authenticated
 * registration, which the isolated test backend rate-limits (HTTP 429).
 */
async function assertPopulatedRollCockpit(
  page: Page,
  viewport: AuditViewport,
  artwork: RollArtworkFixture,
): Promise<void> {
  // Three fixture threads plus these three make a full six-face d6 pool. The
  // long title exercises wrapping, Gallery Five keeps the NO COVER fallback,
  // and the remaining faces exercise deterministic loaded artwork.
  await createThread(page, {
    title: 'Long comic title with an extended subtitle for wrapping',
    format: 'Comic',
    issues_remaining: 2,
    total_issues: 2,
  })
  await createThread(page, {
    title: MISSING_ART_TITLE,
    format: 'Comic',
    issues_remaining: 2,
    total_issues: 2,
  })
  await createThread(page, {
    title: 'Gallery Six',
    format: 'Comic',
    issues_remaining: 2,
    total_issues: 2,
  })
  await gotoRollPage(page)
  await waitForRollPageReady(page)

  if (viewport.width >= MOBILE_BREAKPOINT) {
    // Tablet/desktop keep the cover board and its own geometry contract.
    await assertPopulatedCoverBoardGeometry(page, viewport)
    return
  }

  for (const [width, height] of [
    [320, 480], [320, 568], [375, 667], [390, 844], [393, 852], [430, 932], [viewport.width, viewport.height],
  ]) {
    await page.setViewportSize({ width, height })
    await assertRollCockpitGeometry(page, { width, height })
  }
  const gallery = page.getByTestId('roll-mobile-gallery')
  // Landscape: horizontal containment is required; natural vertical scrolling is
  // permitted by the same exception as unusually short/zoomed viewports (A10).
  await page.setViewportSize({ width: 667, height: 375 })
  await expect(gallery).toBeVisible()
  await expect.poll(async () =>
    page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1)).toBe(true)

  const counter = gallery.locator('.roll-gallery-count')
  const total = Number((await counter.textContent())?.split('/')[1]?.trim() ?? '0')
  expect(total).toBe(6)
  const active = gallery.locator('.roll-cover-center')
  const track = gallery.getByRole('group', { name: 'Comic gallery, use arrow keys to browse' })
  // Candidate inspection may have scrolled the shared root scroller to reveal
  // the arrow buttons; return to the top so pointer swipes land on the track.
  await page.evaluate(() => {
    const root = document.getElementById('root')
    if (root) root.scrollTop = 0
    window.scrollTo(0, 0)
  })
  await settleRender(page)
  const expectedThreadIds = await gallery.locator('[data-roll-face]').evaluateAll((faces) =>
    faces.map((face) => face.getAttribute('data-roll-thread-id') ?? ''))
  expect(expectedThreadIds).not.toContain('')
  expect(new Set(expectedThreadIds).size).toBe(total)
  const visitedThreadIds = new Set([await active.getAttribute('data-roll-thread-id') ?? ''])
  const swipeToNext = async () => {
    const bounds = await track.boundingBox()
    if (!bounds) throw new Error('The mobile gallery track must be visible before swiping')
    const y = bounds.y + bounds.height / 2
    await page.mouse.move(bounds.x + bounds.width * 0.75, y)
    await page.mouse.down()
    await page.mouse.move(bounds.x + bounds.width * 0.25, y, { steps: 6 })
    await page.mouse.up()
  }
  // Use the actual pointer gesture to visit every mapped face and wrap to the
  // first one. Browsing must never turn into vertical document scrolling.
  for (let position = 2; position <= total + 1; position += 1) {
    await swipeToNext()
    await expect(counter).toHaveText(`${position > total ? 1 : position} / ${total}`)
    visitedThreadIds.add(await active.getAttribute('data-roll-thread-id') ?? '')
    await expect.poll(async () =>
      page.evaluate(() => document.documentElement.scrollHeight <= window.innerHeight + 1)).toBe(true)
  }
  expect(visitedThreadIds).toEqual(new Set(expectedThreadIds))
  await track.focus()
  await track.press('ArrowLeft')
  await expect(counter).toHaveText(`${total} / ${total}`)
  await track.press('ArrowRight')
  await expect(counter).toHaveText(`1 / ${total}`)
  await assertDeterministicRollArtwork(gallery, artwork)

  // A11 action matrix in the CI-matched audit: die selection, Shuffle
  // confirmation, Reset Dice mutation and the overflow disclosure. Each action
  // must settle back to a mapped six-face d6 pool.
  const dieButton = page.getByRole('button', { name: /^Current die d\d+$/ })
  const dieDialog = page.getByRole('dialog', { name: 'Select Die' })
  await dieButton.click()
  await expect(dieDialog).toBeVisible()
  await dieDialog.getByRole('button', { name: 'd8', exact: true }).click()
  await expect(dieDialog).toBeHidden()
  await expect(page.getByText('6 of 8 faces in play')).toBeVisible()
  await dieButton.click()
  await expect(dieDialog).toBeVisible()
  await dieDialog.getByRole('button', { name: 'd6', exact: true }).click()
  await expect(dieDialog).toBeHidden()
  await expect(page.getByText('6 in play', { exact: true })).toBeVisible()

  await page.getByRole('button', { name: 'Shuffle queue' }).click()
  const shuffleDialog = page.getByTestId('shuffle-queue-dialog')
  await expect(shuffleDialog).toBeVisible()
  await shuffleDialog.getByTestId('confirm-shuffle-queue').click()
  await expect(shuffleDialog).toBeHidden()
  await expect(page.getByTestId('shuffle-queue-error')).toHaveCount(0)
  await expect.poll(async () => /^\d+ \/ 6$/.test((await counter.textContent()) ?? '')).toBe(true)

  const overflow = page.getByLabel('More Roll actions')
  await overflow.click()
  await expect(page.getByRole('menuitem', { name: 'Reset Dice', exact: true })).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(overflow).toBeFocused()
  await overflow.click()
  await page.getByRole('menuitem', { name: 'Reset Dice', exact: true }).click()
  await expect(dieDialog).toBeVisible()
  await dieDialog.getByTestId('reset-dice').click()
  await expect(dieDialog).toBeHidden()
  await expect.poll(async () => /^\d+ \/ 6$/.test((await counter.textContent()) ?? '')).toBe(true)
  await assertDeterministicRollArtwork(gallery, artwork)

  // Synthetic insets are injected by the test; shipped CSS keeps only env().
  const removeSafeArea = await installSyntheticSafeArea(page, { top: 24, bottom: 34 })
  try {
    await expect.poll(async () => {
      const cover = await gallery.locator('.roll-cover-center').boundingBox()
      const bottom = await page.getByRole('navigation', { name: 'Mobile navigation' }).boundingBox()
      return !!cover && !!bottom && bottom.height >= 90 && cover.y >= 24
        && await page.evaluate(() => document.documentElement.scrollHeight <= window.innerHeight + 1)
    }).toBe(true)
  } finally {
    await removeSafeArea()
  }

  // The landscape check is not the last viewport change: restore the requested
  // phone viewport before the caller writes metadata or captures screenshots.
  await page.setViewportSize({ width: viewport.width, height: viewport.height })
  await expect(gallery).toBeVisible()
  await expect(page.getByTestId('roll-cover-board')).toHaveCount(0)
  await expect.poll(async () => page.evaluate(() => ({
    width: window.innerWidth,
    height: window.innerHeight,
  }))).toEqual({ width: viewport.width, height: viewport.height })
}

const SCENARIOS: Scenario[] = [
  {
    name: 'roll',
    route: '/',
    checkBlankRegions: true,
    prepare: async (page) => {
      await expect(page.getByRole('button', { name: 'Roll the dice' })).toBeVisible()
    },
  },
  {
    name: 'roll-rating',
    route: '/',
    checkBlankRegions: true,
    prepare: enterDeterministicRatingState,
    afterCapture: async (page) => {
      const rateResponse = page.waitForResponse(
        (response) => response.url().includes('/api/v2/issues/') && response.request().method() === 'PATCH',
      )
      await page.getByTestId('save-and-continue').click()
      expect((await rateResponse).ok()).toBe(true)
      await expect(page.getByTestId('rating-pillars-grid')).toBeHidden()
    },
  },
  {
    name: 'queue',
    route: '/queue',
    checkBlankRegions: true,
  },
  {
    name: 'history',
    route: '/history',
    checkBlankRegions: true,
  },
  {
    name: 'crossover-events',
    route: '/continuity-plans/events',
    checkBlankRegions: false,
  },
  {
    name: 'continuity-plans',
    route: '/continuity-plans',
    checkBlankRegions: false,
  },
  {
    name: 'continuity-planner',
    route: '/continuity-plans/new',
    checkBlankRegions: true,
    prepare: async (page) => {
      await expect(page.getByRole('heading', { name: 'New Reading Plan' })).toBeVisible()
    },
  },
  {
    name: 'manual-picker-dialog',
    route: '/',
    checkBlankRegions: false,
    prepare: openManualPicker,
    afterCapture: async (page) => {
      const dialog = page.getByRole('dialog', { name: 'Pick manually' })
      await dialog.getByRole('button', { name: 'Close modal' }).click()
      await expect(dialog).toBeHidden()
    },
  },
]

test.describe('cross-page visual and geometry audit (#2043)', () => {
  test.describe.configure({ mode: 'serial' })

  test.beforeAll(async () => {
    await rm(OUTPUT_DIRECTORY, { recursive: true, force: true })
    await mkdir(SCREENSHOT_DIRECTORY, { recursive: true })
  })

  for (const viewport of VIEWPORTS) {
    test(`${viewport.name} ${viewport.width}x${viewport.height}`, async ({ authenticatedWithThreadsPage, browserName }, testInfo) => {
      const page = authenticatedWithThreadsPage
      const viewportResults: AuditPageResult[] = []

      await installStableAuditResponses(page)
      const artwork = await installDeterministicRollArtwork(page)
      await page.addInitScript({
        content: `(() => {
          const fixedNow = Date.parse(${JSON.stringify(AUDIT_FIXED_NOW)});
          const RealDate = Date;
          class FixedDate extends RealDate {
            constructor(...args) {
              super(...(args.length ? args : [fixedNow]));
            }
            static now() { return fixedNow; }
          }
          window.Date = FixedDate;
        })();`,
      })
      await page.setViewportSize({ width: viewport.width, height: viewport.height })

      for (const scenario of SCENARIOS) {
        await page.goto(scenario.route, { waitUntil: 'domcontentloaded' })
        await waitForApplicationState(page, viewport)
        await page.addStyleTag({
          content: `
            *, *::before, *::after {
              animation-duration: 0s !important;
              animation-delay: 0s !important;
              transition-duration: 0s !important;
              transition-delay: 0s !important;
              caret-color: transparent !important;
            }
          `,
        })
        await scenario.prepare?.(page)
        // Issue #6027: the CI-matched audit observes populated Roll geometry
        // and interactions at the exact head for phone, tablet and desktop —
        // not only in the Night Shift spec, which normal CI does not run.
        const matchedPair = scenario.name === 'roll'
          && (viewport.name === 'phone' || viewport.name === 'desktop')
        let baseline: { screenshot: Buffer; metrics: RollComparisonMetrics } | null = null
        let details: { userAgent: string; viewport: { width: number; height: number }; deviceScaleFactor: number } | null = null
        if (scenario.name === 'roll') {
          await assertPopulatedRollCockpit(page, viewport, artwork)
          details = await page.evaluate(() => ({
            userAgent: navigator.userAgent,
            viewport: { width: window.innerWidth, height: window.innerHeight },
            deviceScaleFactor: window.devicePixelRatio,
          }))
          // Nothing may write evidence at a viewport other than the requested
          // one: the landscape resize must already have been undone.
          expect(details.viewport).toEqual({ width: viewport.width, height: viewport.height })
          if (matchedPair) {
            const beforeCanvas = page.locator('#main-die-3d canvas')
            const beforeMask = (await beforeCanvas.count()) > 0 ? [beforeCanvas] : []
            const baselineStyle = await page.addStyleTag({ content: BASE_ROLL_LAYOUT_CSS })
            await settleRender(page)
            baseline = {
              screenshot: await page.screenshot({
                fullPage: true,
                animations: 'disabled',
                caret: 'hide',
                mask: beforeMask,
                maskColor: '#1c1917',
              }),
              metrics: await readRollComparisonMetrics(page),
            }
            await mkdir(SCREENSHOT_DIRECTORY, { recursive: true })
            await writeFile(
              join(SCREENSHOT_DIRECTORY, `roll-cockpit-before-${viewport.name}.png`),
              baseline.screenshot,
            )
            await baselineStyle.evaluate((node) => node.parentNode?.removeChild(node))
            await settleRender(page)
          }
        }
        await settleRender(page)

        const fileStem = `${scenario.name}-${viewport.name}-${viewport.width}x${viewport.height}`
        const screenshotRelativePath = `screenshots/${fileStem}.png`
        const captured = await captureRenderedAudit(page, {
          scenario: scenario.name,
          route: scenario.route,
          viewport,
          checkBlankRegions: scenario.checkBlankRegions,
        })
        const diceCanvas = page.locator('#main-die-3d canvas')
        const screenshotMask = (await diceCanvas.count()) > 0 ? [diceCanvas] : []
        const screenshot = await page.screenshot({
          path: join(OUTPUT_DIRECTORY, screenshotRelativePath),
          fullPage: true,
          animations: 'disabled',
          caret: 'hide',
          mask: screenshotMask,
          maskColor: '#1c1917',
        })
        if (scenario.name === 'roll' && details) {
          const screenshotSize = pngDimensions(screenshot)
          expect(screenshotSize.width).toBe(viewport.width)
          if (viewport.name === 'phone') {
            expect(screenshotSize.height).toBe(viewport.height)
          } else {
            expect(screenshotSize.height).toBeGreaterThanOrEqual(viewport.height)
          }
          const metadata = [
            `head=${resolveExactHeadSha()}`,
            `base=${resolveBaseSha()}`,
            `baseline=pre-6027 layout constraints reapplied to the exact-head bundle in the same authenticated browser`,
            `browser=${browserName}`,
            `userAgent=${details.userAgent}`,
            `viewport=${JSON.stringify(details.viewport)}`,
            `screenshot=${JSON.stringify(screenshotSize)}`,
            `deviceScaleFactor=${details.deviceScaleFactor}`,
            `viewportClass=${viewport.name}`,
            `before=roll-cockpit-before-${viewport.name}.png`,
            `after=roll-cockpit-after-${viewport.name}.png`,
            'owner defect report: issue #6027; before image reproduces its removed layout constraints',
          ].join('\n')
          await mkdir(SCREENSHOT_DIRECTORY, { recursive: true })
          await writeFile(
            join(SCREENSHOT_DIRECTORY, `roll-cockpit-browser-viewport-details-${viewport.name}.txt`),
            metadata,
          )
          await testInfo.attach(`roll-cockpit-browser-viewport-details-${viewport.name}`, {
            body: metadata,
            contentType: 'text/plain',
          })
        }
        if (matchedPair && baseline) {
          const afterMetrics = await readRollComparisonMetrics(page)
          const coverArea = (metrics: RollComparisonMetrics) =>
            metrics.cover ? metrics.cover.width * metrics.cover.height : 0
          const beforeArea = coverArea(baseline.metrics)
          const afterArea = coverArea(afterMetrics)
          const comparison = {
            head: resolveExactHeadSha(),
            base: resolveBaseSha(),
            browser: browserName,
            viewport: { width: viewport.width, height: viewport.height },
            baselineLabel: 'pre-6027 layout constraints reapplied to the exact-head bundle',
            before: baseline.metrics,
            after: afterMetrics,
            coverArea: { before: beforeArea, after: afterArea },
            result: afterArea > beforeArea * 1.5 && afterMetrics.coverAboveNav
              ? 'head centers a substantially larger active cover above navigation with no added document scroll height'
              : afterMetrics.document.scrollHeight <= baseline.metrics.document.scrollHeight
                ? 'head does not increase document scroll height relative to the reproduced base layout'
                : 'head increased document scroll height relative to the reproduced base layout',
          }
          await writeFile(
            join(SCREENSHOT_DIRECTORY, `roll-cockpit-comparison-${viewport.name}.json`),
            `${JSON.stringify(comparison, null, 2)}\n`,
          )
          await testInfo.attach(`roll-cockpit-before-${viewport.name}`, {
            body: baseline.screenshot,
            contentType: 'image/png',
          })
          await testInfo.attach(`roll-cockpit-after-${viewport.name}`, {
            body: screenshot,
            contentType: 'image/png',
          })
          await testInfo.attach(`roll-cockpit-comparison-${viewport.name}`, {
            body: JSON.stringify(comparison, null, 2),
            contentType: 'application/json',
          })
        }
        const result = { ...captured, screenshot: screenshotRelativePath }
        results.push(result)
        viewportResults.push(result)

        await scenario.afterCapture?.(page)
      }

      expect(viewportResults).toHaveLength(SCENARIOS.length)
      expect(viewportResults.every((result) => result.styleInventory.length > 0)).toBe(true)
    })
  }

  // Issue #5857: the mobile tab bar must stay aligned at narrow phone widths.
  // This lives in the rendered UI audit (not only the p0 suite) so CI produces
  // and uploads the four navigation screenshots as visual evidence.
  test('mobile navigation stays aligned at narrow phone widths', async ({ authenticatedPage }, testInfo) => {
    const page = authenticatedPage
    await page.setViewportSize({ width: 390, height: 844 })
    const mobileNav = page.getByRole('navigation', { name: 'Mobile navigation' })

    for (const width of [320, 375, 390, 430]) {
      await page.setViewportSize({ width, height: 844 })
      await page.goto('/', { waitUntil: 'domcontentloaded' })
      await expect(mobileNav).toBeVisible()
      await expect(mobileNav.locator('.nav-item')).toHaveCount(5)
      await expect(mobileNav.getByRole('link', { name: 'Reading plans page' })).toHaveText('Plans')
      await page.evaluate(async () => { await document.fonts.ready })

      const tabs = await mobileNav.locator('.nav-item').evaluateAll(items => items.map(item => {
        const icon = item.querySelector('svg')
        const label = item.querySelector('.nav-label')
        if (!icon || !label) throw new Error('Navigation tab must have an icon and label')
        const tabRect = item.getBoundingClientRect()
        const iconRect = icon.getBoundingClientRect()
        const labelRect = label.getBoundingClientRect()
        return {
          width: tabRect.width,
          height: tabRect.height,
          left: tabRect.left,
          right: tabRect.right,
          iconTop: iconRect.top,
          labelTop: labelRect.top,
          labelHeight: labelRect.height,
          lineHeight: Number.parseFloat(getComputedStyle(label).lineHeight),
          labelLeft: labelRect.left,
          labelRight: labelRect.right,
        }
      }))

      const first = tabs[0]
      for (const tab of tabs) {
        expect(tab.width).toBeGreaterThanOrEqual(44)
        expect(tab.height).toBeGreaterThanOrEqual(44)
        expect(Math.abs(tab.width - first.width)).toBeLessThanOrEqual(1)
        expect(Math.abs(tab.height - first.height)).toBeLessThanOrEqual(1)
        expect(Math.abs(tab.iconTop - first.iconTop)).toBeLessThanOrEqual(1)
        expect(Math.abs(tab.labelTop - first.labelTop)).toBeLessThanOrEqual(1)
        expect(tab.labelHeight).toBeLessThanOrEqual(tab.lineHeight + 1)
        expect(tab.labelLeft).toBeGreaterThanOrEqual(tab.left - 1)
        expect(tab.labelRight).toBeLessThanOrEqual(tab.right + 1)
        expect(tab.left).toBeGreaterThanOrEqual(0)
        expect(tab.right).toBeLessThanOrEqual(width)
      }

      const screenshot = await mobileNav.screenshot()
      await mkdir(SCREENSHOT_DIRECTORY, { recursive: true })
      await writeFile(join(SCREENSHOT_DIRECTORY, `mobile-navigation-${width}.png`), screenshot)
      await testInfo.attach(`mobile-navigation-${width}`, { body: screenshot, contentType: 'image/png' })
    }
  })

  test.afterAll(async () => {
    const report: AuditReport = {
      schemaVersion: 1,
      generatedAt: AUDIT_FIXED_NOW,
      fixture: 'fresh authenticatedWithThreadsPage user per viewport; three deterministic ten-issue threads plus a six-face d6 Roll cockpit pool (one retained NO COVER candidate, five locally served deterministic covers) at every viewport; volatile username/session timestamps normalized',
      results,
    }
    await writeAuditReport(report, OUTPUT_DIRECTORY)
  })
})
