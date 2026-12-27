/**
 * #7753 browser audit: Roll tag chips open the tag metadata dialog.
 *
 * The report: clicking a tag on the Roll screen should show that tag's
 * metadata — how many other comics carry it, the list of those comics, and
 * the average/median/highest/lowest ratings. This audit drives the real Roll
 * screen at 390 px and 1440 px while `POST /api/v2/roll/offer` is held for 2 s,
 * clicks a direct and an inherited chip, and checks the dialog's counts,
 * rating spread, comic list and viewport containment at both widths.
 *
 * Acceptance map (issue #7753):
 * - "clicking a tag on a roll screen" -> the chip is a real button that opens
 *   the dialog; both direct and inherited chips work.
 * - "how many other comics have that tag and list them" -> Comics/Read/Unread
 *   counts and the paged comic rows (title, issue, status, source, rating).
 * - "average mean and max ratings" -> Average rating, Median, Highest, Lowest.
 * - "all useful data" -> direct assignment counts and the comic count range.
 * - "390 px and 1440 px with 2 s injected on roll/offer" -> VIEWPORTS and
 *   delayOffer, with the dialog kept inside the viewport at each width.
 */
import { setTimeout as delayResponse } from 'node:timers/promises'
import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'
import { openRollPage } from './rollStageFixtures'
import type {
  EffectiveTagsResponse,
  Tag,
  TagInsights,
  TagInsightsComic,
} from '../services/api-tags'

const OFFER_DELAY_MS = 2000
/** The offer the shared fixtures answer carries issue_id 10. */
const FIXTURE_ISSUE_ID = 10

const VIEWPORTS = [
  { name: 'phone-390x844', width: 390, height: 844 },
  { name: 'desktop-1440x900', width: 1440, height: 900 },
] as const

function makeTag(id: number, name: string, color: string): Tag {
  return {
    id,
    name,
    normalized_name: name.toLowerCase(),
    scope: 'private',
    owner_user_id: 1,
    color,
    created_at: '',
    updated_at: '',
  }
}

const directTag = makeTag(1, 'character:Ben Urich', '#DC2626')
const inheritedTag = makeTag(2, 'team:Defenders', '#2563EB')

/** The rolled issue carries one direct character tag and one inherited team tag. */
function effectiveTagPayload(): EffectiveTagsResponse {
  return {
    target_type: 'Issue',
    target_id: FIXTURE_ISSUE_ID,
    direct_tags: [directTag],
    effective_tags: [
      {
        tag: directTag,
        direct: true,
        sources: [{ target_type: 'Issue', target_id: FIXTURE_ISSUE_ID, display_name: '#10' }],
      },
      {
        tag: inheritedTag,
        direct: false,
        sources: [{ target_type: 'Thread', target_id: 1, display_name: 'Stage Comic 1' }],
      },
    ],
  }
}

function comic(issueId: number, issueNumber: string, status: 'read' | 'unread', rating: number | null): TagInsightsComic {
  return {
    issue_id: issueId,
    thread_id: 3,
    thread_title: 'Cable',
    issue_number: issueNumber,
    status,
    read_at: status === 'read' ? '2026-12-01T00:00:00.000Z' : null,
    rating,
    sources: ['Issue', 'Thread'],
  }
}

/** Reader-scoped insights for the direct tag: mixed ratings and a second page. */
function directInsights(): TagInsights {
  return {
    tag: directTag,
    assignments_by_target_type: { Issue: 2, ReadingList: 1, Thread: 1 },
    total_assignments: 4,
    comic_count: 60,
    read_comics: 40,
    unread_comics: 20,
    ratings: {
      rated_comics: 55,
      average: 3.45,
      median: 3.5,
      minimum: 0.5,
      maximum: 5,
    },
    comics: [
      comic(1, '1', 'unread', null),
      comic(2, '2', 'read', 4.5),
    ],
    limit: 50,
    next_cursor: 'after-page-1',
    has_more: true,
  }
}

/** Reader-scoped insights for the inherited tag: one short page. */
function inheritedInsights(): TagInsights {
  return {
    tag: inheritedTag,
    assignments_by_target_type: { Issue: 1, Thread: 1 },
    total_assignments: 2,
    comic_count: 4,
    read_comics: 3,
    unread_comics: 1,
    ratings: {
      rated_comics: 4,
      average: 4.25,
      median: 4.25,
      minimum: 4,
      maximum: 5,
    },
    comics: [
      comic(31, '3', 'read', 4.5),
      comic(32, '4', 'read', 4),
      comic(33, '5', 'read', 4.5),
      comic(34, '6', 'unread', null),
    ],
    limit: 50,
    next_cursor: null,
    has_more: false,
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

/** Answer the rolled issue's tags and both tag insights reads. */
async function installTagFixtures(page: Page): Promise<void> {
  await page.route(`**/api/v2/tags/effective/issues/${FIXTURE_ISSUE_ID}`, (route) =>
    route.fulfill({ json: effectiveTagPayload() }),
  )
  await page.route(`**/api/v2/tags/${directTag.id}/insights*`, (route) =>
    route.fulfill({ json: directInsights() }),
  )
  await page.route(`**/api/v2/tags/${inheritedTag.id}/insights*`, (route) =>
    route.fulfill({ json: inheritedInsights() }),
  )
}

for (const viewport of VIEWPORTS) {
  test(`#7753 tag chip opens the tag metadata dialog at ${viewport.name}`, async ({ page }, info) => {
    await openRollPage(page, viewport)
    await installTagFixtures(page)
    const offer = await delayOffer(page)

    const die = page.locator('#main-die-3d')
    await expect(die).toBeEnabled({ timeout: 15_000 })
    await die.click()

    const tags = page.getByTestId('rolled-issue-tags')
    await expect(tags).toBeVisible({ timeout: OFFER_DELAY_MS + 20_000 })

    // Both direct and inherited chips are real buttons that open the details.
    const directChip = tags.getByRole('button', { name: 'View details for tag Ben Urich' })
    const inheritedChip = tags.getByRole('button', { name: 'View details for tag Defenders' })
    await expect(directChip).toBeVisible()
    await expect(inheritedChip).toBeVisible()
    await expect(tags.getByRole('button', { name: /^Remove tag/ })).toHaveCount(0)

    await directChip.click()
    const dialog = page.getByRole('dialog')
    await expect(dialog).toBeVisible()
    await expect(dialog.getByRole('heading', { name: 'Tag · character:Ben Urich' })).toBeVisible()

    // Counts, rating spread and direct assignments from the insights read.
    const stat = (label: string) =>
      dialog.locator('dt').filter({ hasText: new RegExp(`^${label}$`) }).locator('xpath=following-sibling::dd')
    await expect(stat('Comics')).toHaveText('60')
    await expect(stat('Read')).toHaveText('40')
    await expect(stat('Unread')).toHaveText('20')
    await expect(stat('Rated')).toHaveText('55')
    await expect(stat('Average rating')).toHaveText('3.45')
    await expect(stat('Median')).toHaveText('3.50')
    await expect(stat('Highest')).toHaveText('5.00')
    await expect(stat('Lowest')).toHaveText('0.50')
    await expect(
      dialog.getByText('Direct assignments: 2 issues, 1 reading list, 1 series.'),
    ).toBeVisible()

    // The paged comic list shows each comic's status, source and rating.
    await expect(dialog.getByText('1–2 of 60')).toBeVisible()
    await expect(dialog.getByText('Cable #1', { exact: true })).toBeVisible()
    await expect(dialog.getByText('Cable #2', { exact: true })).toBeVisible()
    await expect(dialog.getByText('Unread · direct · from series')).toBeVisible()
    await expect(dialog.getByText('4.5 / 5')).toBeVisible()
    await expect(dialog.getByText('Not rated')).toBeVisible()
    await expect(dialog.getByRole('button', { name: 'Next' })).toBeEnabled()

    // The dialog fits inside the viewport at both widths.
    const box = await dialog.boundingBox()
    expect(box).not.toBeNull()
    expect(box?.x ?? -1).toBeGreaterThanOrEqual(-1)
    expect((box?.x ?? 0) + (box?.width ?? 0)).toBeLessThanOrEqual(viewport.width + 1)
    expect(box?.y ?? -1).toBeGreaterThanOrEqual(-1)
    expect((box?.y ?? 0) + (box?.height ?? 0)).toBeLessThanOrEqual(viewport.height + 1)

    const screen = `tag-insights-${viewport.width}.png`
    const path = info.outputPath(screen)
    await page.screenshot({ path })
    await info.attach(screen, { path, contentType: 'image/png' })

    // Close, then open the inherited chip: it has its own metadata view.
    await dialog.getByRole('button', { name: 'Close modal' }).click()
    await expect(dialog).toBeHidden()
    await inheritedChip.click()
    await expect(dialog).toBeVisible()
    await expect(dialog.getByRole('heading', { name: 'Tag · team:Defenders' })).toBeVisible()
    await expect(stat('Comics')).toHaveText('4')
    await expect(stat('Average rating')).toHaveText('4.25')
    await expect(stat('Highest')).toHaveText('5.00')
    await expect(stat('Lowest')).toHaveText('4.00')
    await expect(dialog.getByText('Direct assignments: 1 issue, 1 series.')).toBeVisible()
    await expect(dialog.getByText('1–4 of 4')).toBeVisible()
    await expect(dialog.getByText('Cable #3', { exact: true })).toBeVisible()
    await expect(dialog.getByText('Cable #6', { exact: true })).toBeVisible()
    await expect(dialog.getByRole('button', { name: 'Next' })).toHaveCount(0)

    expect(offer.offers).toBe(1)
  })
}
