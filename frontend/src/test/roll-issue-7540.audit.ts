/**
 * #7540 browser audit: the Roll result groups tags under Characters and Teams.
 *
 * The reported defect: the "Your next comic" card stacked every tag as
 * `character:Ben Urich ×` with a delete control even in read mode. The
 * approved four-state spec (#7496, State 3) asks for grouped headings,
 * prefix-free character/team names, a "+N more" collapse after six chips,
 * and × only in Edit tags mode. This audit drives the real Roll screen at
 * 390 px and 1440 px while `POST /api/v2/roll/offer` is held for 2 s, and
 * measures the tap, the offer answer and the grouped tags inside the page.
 *
 * Acceptance map (issue #7540):
 * - "Group them under headings" -> Characters/Teams headings and named lists.
 * - "drop the prefixes" -> no `character:`/`team:` text; Other tags keep names.
 * - "collapse after ~6 with +N more" -> six chips, "+2 more", "Show fewer".
 * - "show × only in Edit tags mode" -> no Remove tag in the read section,
 *   Remove tag inside the editor dialog.
 * - "390 px and 1440 px with 2 s injected on roll/offer" -> VIEWPORTS and
 *   delayOffer; "timings measured inside the page" -> installTimeline.
 * - "truncated even on desktop" -> every group list wraps inside its width.
 */
import { setTimeout as delayResponse } from 'node:timers/promises'
import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'
import { openRollPage } from './rollStageFixtures'
import type { EffectiveTagsResponse, Tag } from '../services/api-tags'

const OFFER_DELAY_MS = 2000
/** The offer the shared fixtures answer carries issue_id 10. */
const FIXTURE_ISSUE_ID = 10

const VIEWPORTS = [
  { name: 'phone-390x844', width: 390, height: 844 },
  { name: 'desktop-1440x900', width: 1440, height: 900 },
] as const

const CHARACTER_NAMES = [
  'Ben Urich',
  'Kate Bishop',
  'Jessica Jones',
  'Luke Cage',
  'Danny Rand',
  'Misty Knight',
  'Colleen Wing',
  'Elektra Natchios',
] as const
const TEAM_NAMES = ['Defenders', 'Heroes for Hire'] as const
const OTHER_NAME = 'street level'
const CHIP_COLORS = ['#DC2626', '#2563EB', '#16A34A', '#D97706']

interface PageTimeline {
  tapAt: number | null
  offerDoneAt: number | null
  tagsAt: number | null
}

declare global {
  interface Window {
    /** In-page timeline this audit reads back (#7540). */
    __roll7540?: PageTimeline
  }
}

function chipColor(index: number): string {
  return CHIP_COLORS[index % CHIP_COLORS.length] ?? '#DC2626'
}

function makeTag(id: number, name: string): Tag {
  return {
    id,
    name,
    normalized_name: name.toLowerCase(),
    scope: 'private',
    owner_user_id: 1,
    color: chipColor(id - 1),
    created_at: '',
    updated_at: '',
  }
}

/** Directly assigned fixture tags: eight characters, two teams, one catch-all. */
function tagPayload(): EffectiveTagsResponse {
  const names = [
    ...CHARACTER_NAMES.map((name) => `character:${name}`),
    ...TEAM_NAMES.map((name) => `team:${name}`),
    OTHER_NAME,
  ]
  const direct = names.map((name, index) => makeTag(index + 1, name))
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

/** Hold every POST offer for 2 s, then answer from the shared fixtures. */
async function delayOffer(page: Page): Promise<{ offers: number }> {
  const state = { offers: 0 }
  await page.route('**/api/v2/roll/offer', async (route) => {
    if (route.request().method() === 'POST') {
      state.offers += 1
      // Simulate service latency on this mocked response only.
      await delayResponse(OFFER_DELAY_MS)
    }
    return route.fallback()
  })
  return state
}

/** Answer the rolled issue's effective-tags read with the grouped fixture tags. */
async function installTagFixture(page: Page): Promise<void> {
  await page.route(`**/api/v2/tags/effective/issues/${FIXTURE_ISSUE_ID}`, (route) =>
    route.fulfill({ json: tagPayload() }),
  )
}

/** Record the tap, the offer answer and the first grouped heading in the page. */
async function installTimeline(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const timeline: PageTimeline = { tapAt: null, offerDoneAt: null, tagsAt: null }
    window.__roll7540 = timeline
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
    new MutationObserver(() => {
      if (timeline.tagsAt == null && document.querySelector('[data-testid="rolled-issue-tags"] h4')) {
        timeline.tagsAt = performance.now()
      }
    }).observe(document, { childList: true, subtree: true })
  })
}

for (const viewport of VIEWPORTS) {
  test(`#7540 groups roll-result tags under headings at ${viewport.name}`, async ({ page }) => {
    await installTimeline(page)
    await openRollPage(page, viewport)
    await installTagFixture(page)
    const offer = await delayOffer(page)

    const die = page.locator('#main-die-3d')
    await expect(die).toBeEnabled({ timeout: 15_000 })
    await die.click()

    const tags = page.getByTestId('rolled-issue-tags')
    await expect(tags).toBeVisible({ timeout: OFFER_DELAY_MS + 20_000 })
    await expect(tags.getByText('Characters & teams', { exact: true })).toBeVisible()

    const characters = tags.getByRole('list', { name: 'Characters' })
    const teams = tags.getByRole('list', { name: 'Teams' })
    const other = tags.getByRole('list', { name: 'Other tags' })
    await expect(tags.getByRole('heading', { name: 'Characters', exact: true })).toBeVisible()
    await expect(tags.getByRole('heading', { name: 'Teams', exact: true })).toBeVisible()
    await expect(tags.getByRole('heading', { name: 'Other tags', exact: true })).toBeVisible()

    // Prefixes are dropped for the named groups; unknown names keep their spelling.
    // Assert each chip's own li text: the ul's textContent concatenates the
    // chip names without separators, so a container-level array match can
    // never express the expected names.
    await expect(characters.locator('li')).toHaveCount(6)
    await expect(characters.locator('li')).toHaveText([...CHARACTER_NAMES.slice(0, 6)])
    await expect(characters).not.toContainText('character:')
    await expect(teams.locator('li')).toHaveCount(2)
    await expect(teams.locator('li')).toHaveText([...TEAM_NAMES])
    await expect(teams).not.toContainText('team:')
    await expect(other.locator('li')).toHaveCount(1)
    await expect(other).toContainText(OTHER_NAME)

    // Collapse after six chips, expand with "+2 more", then collapse again.
    const more = tags.getByRole('button', { name: '+2 more' })
    await expect(more).toBeVisible()
    await expect(more).toHaveAttribute('aria-expanded', 'false')
    const listId = await characters.getAttribute('id')
    expect(listId).not.toBeNull()
    await expect(more).toHaveAttribute('aria-controls', listId ?? '')
    await more.click()
    await expect(characters.locator('li')).toHaveCount(8)
    await expect(characters.locator('li')).toHaveText([...CHARACTER_NAMES])
    const fewer = tags.getByRole('button', { name: 'Show fewer' })
    await expect(fewer).toHaveAttribute('aria-expanded', 'true')
    await fewer.click()
    await expect(characters.locator('li')).toHaveCount(6)

    // Read mode offers no ×; the chips wrap inside the viewport instead of
    // truncating into a horizontal scroll at either width.
    await expect(tags.getByRole('button', { name: /^Remove tag/ })).toHaveCount(0)
    const sectionBox = await tags.boundingBox()
    expect(sectionBox).not.toBeNull()
    const left = sectionBox?.x ?? 0
    expect(left).toBeGreaterThanOrEqual(-1)
    expect(left + (sectionBox?.width ?? 0)).toBeLessThanOrEqual(viewport.width + 1)
    const lists = await tags.evaluate((section) =>
      Array.from(section.querySelectorAll('ul')).map((list) => ({
        label: list.getAttribute('aria-label') ?? '',
        scrollWidth: list.scrollWidth,
        clientWidth: list.clientWidth,
      })),
    )
    expect(lists.length).toBe(3)
    for (const list of lists) {
      expect(list.scrollWidth, `${list.label} wraps instead of scrolling`).toBeLessThanOrEqual(list.clientWidth + 1)
    }

    // Edit tags mode is where × lives.
    await page.getByRole('button', { name: 'Manage', exact: true }).click()
    await page.getByRole('menuitem', { name: 'Edit tags' }).click()
    const dialog = page.getByRole('dialog')
    await expect(dialog).toBeVisible()
    await expect(dialog.getByRole('button', { name: 'Remove tag character:Ben Urich' })).toBeVisible()
    await dialog.getByRole('button', { name: 'Close modal' }).click()
    await expect(dialog).toBeHidden()

    // Timings come from performance.now() inside the page, never from waits.
    const raw = await page.evaluate(() => JSON.stringify(window.__roll7540))
    const timeline: PageTimeline = JSON.parse(raw)
    expect(timeline.tapAt).not.toBeNull()
    expect(timeline.offerDoneAt).not.toBeNull()
    expect(timeline.tagsAt).not.toBeNull()
    const tapAt = timeline.tapAt ?? 0
    const offerDoneAt = timeline.offerDoneAt ?? 0
    const tagsAt = timeline.tagsAt ?? 0
    expect(offerDoneAt - tapAt).toBeGreaterThanOrEqual(OFFER_DELAY_MS - 50)
    expect(tagsAt).toBeGreaterThanOrEqual(offerDoneAt)
    expect(offer.offers).toBe(1)
  })
}
