/**
 * #7545 browser audit: result sections hold fixed skeleton slots while
 * their reads are in flight, so nothing jumps when they arrive.
 *
 * The reported defect: summary, tags, credits and prediction arrived
 * separately and the page jumped — Daredevil looked like a wall of data
 * and Void Rivals looked empty. The approved four-state spec (#7496,
 * State 3) lays the result out as cover, series + issue, story title,
 * writer · artist · year, why, then collapsed Summary and Characters &
 * teams. This audit drives the real Roll screen in the audit config's
 * 390 px and 1440 px projects with 2 s injected on
 * `POST /api/v2/roll/offer`, holds the metadata, tags and affinity reads
 * behind gates, and measures each section's slot while its skeleton
 * shows and again after the real content lands. Timings come from
 * `performance.now()` inside the page.
 *
 * Acceptance map (issue #7545):
 * - "Give each section a fixed skeleton per the spec's layout" -> story
 *   title, credits, summary, tags and prediction skeletons are present
 *   and measurable while their reads are held.
 * - "reserve space so nothing jumps as metadata arrives" -> each slot's
 *   height (and the Read it button's position) moves by at most 4 px
 *   between skeleton and loaded content for this fixture.
 * - "390 px and 1440 px with 2 s injected on roll/offer" -> the audit
 *   projects supply both viewports; delayOffer holds the offer for 2 s.
 */
import { setTimeout as delayResponse } from 'node:timers/promises'
import { expect, test } from './fixtures'
import { FIXTURE_COVER_URL, openRollPage } from './rollStageFixtures'
import type { EffectiveTagsResponse, Tag } from '../services/api-tags'

const OFFER_DELAY_MS = 2000
/** The offer the shared fixtures answer carries issue_id 10. */
const FIXTURE_ISSUE_ID = 10
/** Slot-height tolerance between skeleton and loaded content, in px. */
const MAX_SLOT_SHIFT_PX = 4

/** Short enough to be three summary lines in the desktop cover rail. */
const METADATA = {
  comicvine_issue_id: '34567',
  comicvine_url: null,
  series_name: 'Stage Comic 1',
  series_id: 8,
  issue_number: '1',
  name: 'The Glass City',
  description: 'Mara Vale walks the glass city at dawn, following a ledger that should not exist and a name she has tried to forget.',
  image_url: null,
  cover_date: '2020-04-01',
  store_date: null,
  creators: [
    { name: 'Robin Vale', roles: ['writer'] },
    { name: 'Alex Moss', roles: ['penciller'] },
  ],
  story_arcs: [],
}

const AFFINITY = {
  issue_id: FIXTURE_ISSUE_ID,
  status: 'insufficient_history',
  estimate: 3.5,
  personal_mean: null,
  model: 'fallback_equal_namespaces',
  history_rows: 0,
  matching_evidence_issues: 0,
  contributions: [],
}

function makeTag(id: number, name: string): Tag {
  return {
    id,
    name,
    normalized_name: name.toLowerCase(),
    scope: 'private',
    owner_user_id: 1,
    color: '#DC2626',
    created_at: '',
    updated_at: '',
  }
}

/** One Characters group, three chips: the loaded height the skeleton reserves. */
function tagPayload(): EffectiveTagsResponse {
  const direct = ['character:Alana', 'character:Marco', 'character:Yara']
    .map((name, index) => makeTag(index + 1, name))
  return {
    target_type: 'Issue',
    target_id: FIXTURE_ISSUE_ID,
    direct_tags: direct,
    effective_tags: direct.map((tag) => ({
      tag,
      direct: true,
      sources: [{ target_type: 'Issue', target_id: FIXTURE_ISSUE_ID, display_name: '#10' }],
    })),
  }
}

interface PageTimeline {
  tapAt: number | null
  offerDoneAt: number | null
}

declare global {
  interface Window {
    /** In-page timeline this audit reads back (#7545). */
    __roll7545?: PageTimeline
  }
}

/** Record the tap and the offer answer in the page. */
async function installTimeline(page: import('@playwright/test').Page): Promise<void> {
  await page.addInitScript(() => {
    const timeline: PageTimeline = { tapAt: null, offerDoneAt: null }
    window.__roll7545 = timeline
    const open = XMLHttpRequest.prototype.open
    XMLHttpRequest.prototype.open = function patchedOpen(
      this: XMLHttpRequest,
      ...args: [method: string, url: string | URL, async?: boolean, username?: string | null, password?: string | null]
    ): void {
      const [method, url] = args
      const href = String(url)
      if (href.includes('/roll/offer')) {
        this.addEventListener('loadend', () => { timeline.offerDoneAt = performance.now() })
      }
      open.call(this, method, url, args[2] ?? true, args[3], args[4])
    }
    document.addEventListener('pointerdown', () => { timeline.tapAt ??= performance.now() }, { capture: true })
  })
}

/** Hold every POST offer for 2 s, then answer from the shared fixtures. */
async function delayOffer(page: import('@playwright/test').Page): Promise<void> {
  await page.route('**/api/v2/roll/offer', async (route) => {
    if (route.request().method() === 'POST') {
      // Simulate service latency on this mocked response only.
      await delayResponse(OFFER_DELAY_MS)
    }
    return route.fallback()
  })
}

test('#7545 result sections reserve fixed skeleton slots at this viewport', async ({ page }, info) => {
  const viewport = page.viewportSize()
  if (!viewport) throw new Error('Audit requires a viewport')

  let releaseMetadata!: () => void
  let releaseTags!: () => void
  let releaseAffinity!: () => void
  const metadataGate = new Promise<void>((resolve) => { releaseMetadata = resolve })
  const tagsGate = new Promise<void>((resolve) => { releaseTags = resolve })
  const affinityGate = new Promise<void>((resolve) => { releaseAffinity = resolve })

  await installTimeline(page)
  await openRollPage(page, viewport, { value: 6 }, {
    coverUrl: FIXTURE_COVER_URL,
    offers: [{
      threadId: 1, issueId: FIXTURE_ISSUE_ID, title: 'Stage Comic 1', issueNumber: '1', result: 1,
      explanation: 'Next unread issue in your queue.',
    }],
  })
  await delayOffer(page)
  await page.route(`**/api/v2/issues/${FIXTURE_ISSUE_ID}/comicvine**`, async (route) => {
    await metadataGate
    return route.fulfill({ json: METADATA })
  })
  await page.route(`**/api/v2/tags/effective/issues/${FIXTURE_ISSUE_ID}**`, async (route) => {
    await tagsGate
    return route.fulfill({ json: tagPayload() })
  })
  await page.route(`**/api/v2/issues/${FIXTURE_ISSUE_ID}/affinity**`, async (route) => {
    await affinityGate
    return route.fulfill({ json: AFFINITY })
  })

  const die = page.getByTestId('main-die-3d')
  await expect(die).toBeEnabled({ timeout: 15_000 })
  await die.click()

  const offer = page.getByRole('region', { name: 'Your next comic' })
  await expect(offer.getByRole('button', { name: 'Read it' })).toBeVisible({ timeout: OFFER_DELAY_MS + 20_000 })

  // While metadata is held, the story and credits slots are skeletons.
  const storySkeleton = page.getByTestId('roll-result-story-skeleton')
  const creditsSkeleton = page.getByTestId('roll-result-credits-skeleton')
  await expect(storySkeleton).toBeVisible()
  await expect(creditsSkeleton).toBeVisible()
  await expect(page.getByTestId('comic-summary-skeleton')).toBeVisible()
  await expect(page.getByTestId('roll-result-details-skeleton')).toBeVisible()
  await expect(page.getByTestId('tag-chips-skeleton')).toBeVisible()

  const storySkeletonBox = await storySkeleton.boundingBox()
  const creditsBoxHeld = await offer.getByTestId('roll-result-credits').boundingBox()
  const readItBoxHeld = await offer.getByRole('button', { name: 'Read it' }).boundingBox()
  const summarySkeletonBox = await page.getByTestId('comic-summary-skeleton').boundingBox()
  const tagsBoxHeld = await page.getByTestId('rolled-issue-tags').boundingBox()
  for (const [name, box] of Object.entries({ storySkeletonBox, creditsBoxHeld, readItBoxHeld, summarySkeletonBox, tagsBoxHeld })) {
    expect(box, name).not.toBeNull()
  }

  // Metadata lands: story, credits and summary fill their reserved slots.
  releaseMetadata()
  await expect(offer.getByTestId('comic-story-title')).toHaveText(METADATA.name, { timeout: 15_000 })
  await expect(offer.getByTestId('roll-result-credits')).toContainText('Writer: Robin Vale')
  await expect(offer.getByTestId('roll-result-credits')).toContainText('Artist: Alex Moss')
  await expect(storySkeleton).toHaveCount(0)
  await expect(creditsSkeleton).toHaveCount(0)
  await expect(page.getByTestId('comic-summary-skeleton')).toHaveCount(0)

  const storyBox = await offer.getByTestId('comic-story-title').boundingBox()
  const creditsBox = await offer.getByTestId('roll-result-credits').boundingBox()
  const readItBox = await offer.getByRole('button', { name: 'Read it' }).boundingBox()
  const summaryDetailsHeight = await page.evaluate(() =>
    document.querySelector('[data-testid="comic-summary"]')?.closest('details')?.getBoundingClientRect().height ?? null)
  expect(summaryDetailsHeight).not.toBeNull()
  expect(Math.abs((storyBox?.height ?? 0) - (storySkeletonBox?.height ?? 0)), 'story slot').toBeLessThanOrEqual(MAX_SLOT_SHIFT_PX)
  expect(Math.abs((creditsBox?.height ?? 0) - (creditsBoxHeld?.height ?? 0)), 'credits slot').toBeLessThanOrEqual(MAX_SLOT_SHIFT_PX)
  expect(Math.abs((readItBox?.y ?? 0) - (readItBoxHeld?.y ?? 0)), 'Read it position').toBeLessThanOrEqual(MAX_SLOT_SHIFT_PX)
  expect(Math.abs((summaryDetailsHeight ?? 0) - (summarySkeletonBox?.height ?? 0)), 'summary slot').toBeLessThanOrEqual(MAX_SLOT_SHIFT_PX)

  // Tags land: the grouped section fills the slot its skeleton reserved.
  releaseTags()
  const tagsSection = page.getByTestId('rolled-issue-tags')
  await expect(tagsSection.getByRole('heading', { name: 'Characters', exact: true })).toBeVisible({ timeout: 15_000 })
  await expect(page.getByTestId('tag-chips-skeleton')).toHaveCount(0)
  const tagsBox = await tagsSection.boundingBox()
  expect(Math.abs((tagsBox?.height ?? 0) - (tagsBoxHeld?.height ?? 0)), 'tags slot').toBeLessThanOrEqual(MAX_SLOT_SHIFT_PX)

  // State 4: the prediction reserves its second line while affinity loads.
  await offer.getByRole('button', { name: 'Read it' }).click()
  const affinity = page.getByTestId('issue-affinity-panel')
  await expect(page.getByTestId('issue-affinity-skeleton')).toBeVisible()
  await expect(affinity).toContainText('Loading…')
  const affinityBoxHeld = await affinity.boundingBox()
  releaseAffinity()
  await expect(affinity).toContainText('3.5 / 5', { timeout: 15_000 })
  await expect(affinity).toContainText('Default estimate')
  await expect(page.getByTestId('issue-affinity-skeleton')).toHaveCount(0)
  const affinityBox = await affinity.boundingBox()
  expect(Math.abs((affinityBox?.height ?? 0) - (affinityBoxHeld?.height ?? 0)), 'prediction slot').toBeLessThanOrEqual(MAX_SLOT_SHIFT_PX)

  // Timings come from performance.now() inside the page, never from waits.
  const raw = await page.evaluate(() => JSON.stringify(window.__roll7545))
  const timeline: PageTimeline = JSON.parse(raw)
  expect(timeline.tapAt).not.toBeNull()
  expect(timeline.offerDoneAt).not.toBeNull()
  expect((timeline.offerDoneAt ?? 0) - (timeline.tapAt ?? 0)).toBeGreaterThanOrEqual(OFFER_DELAY_MS - 50)

  await info.attach('skel7545-measurements.json', {
    body: JSON.stringify({
      viewport,
      storySkeletonHeight: storySkeletonBox?.height,
      storyHeight: storyBox?.height,
      creditsHeldHeight: creditsBoxHeld?.height,
      creditsHeight: creditsBox?.height,
      readItHeldY: readItBoxHeld?.y,
      readItY: readItBox?.y,
      summarySkeletonHeight: summarySkeletonBox?.height,
      summaryDetailsHeight,
      tagsHeldHeight: tagsBoxHeld?.height,
      tagsHeight: tagsBox?.height,
      affinityHeldHeight: affinityBoxHeld?.height,
      affinityHeight: affinityBox?.height,
      timeline,
    }, null, 2),
    contentType: 'application/json',
  })
})
