/** #6793: real Roll route, renderer and generated API client, no reader data. */
import { expect, type Page } from '@playwright/test'
import type { components } from '../generated/openapi'

type EligibleIssueIdsResponse = components['schemas']['RollEligibleIssueIdsResponse']
type GetTagFiltersResponse = components['schemas']['RollTagFiltersResponse']
type OfferResponse = components['schemas']['RollOfferResponse']
import type { Tag } from '../services/api-tags'
import type { RollFace } from '../services/rollResourcesApi'
import { test } from './fixtures'
import { openRollCandidates } from './rollCandidates'
import { FIXTURE_COVER_URL, installFixtures } from './rollStageFixtures'

declare global {
  interface Window {
    rollAtlasLabels?: string[]
  }
}

const tag: Tag = {
  id: 7, name: 'Print only', normalized_name: 'print only', color: 'red', scope: 'private',
  owner_user_id: 1, created_at: '2026-01-01T00:00:00Z', updated_at: '2026-01-01T00:00:00Z',
}

function eligible(count: number, ranked: boolean): EligibleIssueIdsResponse {
  const threads = Array.from({ length: count }, (_, i) => i + 1)
  const faces: RollFace[] = threads.map(number => ({
    number, kind: 'comic', thread_id: number, issue_id: number * 10,
  }))
  if (count >= 2) {
    for (let number = count + 1; number <= 20; number++) {
      faces.push(ranked && number === 20
        ? { number, kind: 'deep_cut', thread_id: 2, issue_id: 20, reason: 'Oldest last read' }
        : { number, kind: 'roll_again' })
    }
  }
  return {
    die: 20, graph_status: 'ok', pool_reason: count ? 'ready' : 'all_filtered_out',
    thread_ids: threads, issue_ids: threads.map(id => id * 10),
    face_plan: {
      die: 20, comic_count: count, requires_roll: count >= 2, faces,
      resolving_faces: faces.flatMap(face => face.kind === 'roll_again' ? [] : [face.number]),
    },
  }
}

async function open(page: Page, initial: number, landings: number[], ranked = false, mismatchFirst = false) {
  let count = initial
  const writes: string[] = []
  // Observe actual atlas paints: an unused physical tile is marked with a dash.
  // Only inspect the most recent d20 atlas, not a transient pre-load render.
  await page.addInitScript(() => {
    let atlas: HTMLCanvasElement | null = null
    const proto = CanvasRenderingContext2D.prototype
    const paint = proto.fillText
    proto.fillText = function (text, x, y, maxWidth) {
      if (this.canvas.width * 4 === this.canvas.height * 5) {
        if (this.canvas !== atlas) {
          atlas = this.canvas
          window.rollAtlasLabels = []
        }
        window.rollAtlasLabels?.push(text)
      }
      paint.call(this, text, x, y, maxWidth)
    }
  })
  await installFixtures(page, { value: 20 }, { coverUrl: FIXTURE_COVER_URL })
  await page.route('**/api/v2/roll/**', async route => {
    const request = route.request()
    const path = new URL(request.url()).pathname
    if (request.method() !== 'GET') writes.push(request.method() + ' ' + path)
    if (path.endsWith('/tagFilters')) {
      if (request.method() === 'PUT') {
        expect(request.postDataJSON()).toMatchObject({ exclude_tag_ids: [], include_tag_ids: [] })
        count = 20
      }
      const json: GetTagFiltersResponse = {
        active: count < 20, include_mode: 'any', include_tags: [], exclude_tags: count < 20 ? [tag] : [],
      }
      return route.fulfill({ json })
    }
    if (path.endsWith('/eligible-issue-ids')) return route.fulfill({ json: eligible(count, ranked) })
    if (path.endsWith('/offer')) {
      expect(request.postDataJSON()).toMatchObject({ snoozed_thread_ids: [], idempotency_key: expect.any(String) })
      const json: OfferResponse = {
        thread_id: 2, issue_id: mismatchFirst && writes.length === 1 ? 999 : 20, title: 'Stage Comic 2', issue_number: '1', result: 2,
        die_size: 20, issues_remaining: 2, queue_position: 2, offset: 0, snoozed_count: 0,
        face_landings: landings, resolving_face: ranked ? 20 : 2, direct_face: 2,
        explanation: null, reading_progress: null, last_rolled_result: null,
        next_issue_id: null, next_issue_number: null, snoozed_thread_id: null, total_issues: null,
      }
      return route.fulfill({ json })
    }
    return route.fallback()
  })
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  await expect(page.locator('[data-roll-pool]')).toHaveAttribute('aria-label', new RegExp('^' + count + ' in play,'))
  if (count >= 2) {
    await expect(page.locator('.dice-3d canvas')).toBeVisible()
    await expect(page.locator('.dice-3d')).toHaveAttribute('data-art-ready', 'true')
    const labels = await page.evaluate(() => window.rollAtlasLabels)
    expect(labels).toEqual(Array.from({ length: count }, (_, i) => String(i + 1)))
    if (count < 20) {
      const activeFilters = page.getByTestId('roll-tag-filters')
      await expect(activeFilters).toContainText('Excluding')
      await expect(activeFilters.getByText(tag.name)).toHaveClass(/line-through/)
      await expect(page.locator('[data-smaller-than-die]')).toContainText((20 - count) + ' carry a special action')
    }
  }
  return writes
}

// Die-matching pool sizes only: other sizes play a non-die animation (#8120).
for (const count of [12, 10, 2, 20]) {
  test('d20 with ' + count + ' comics settles the authoritative sequence in one offer', async ({ page }) => {
    const actions = count === 20 ? [] : [19, 20]
    const writes = await open(page, count, [...actions, 2])
    const die = page.getByTestId('main-die-3d')
    await die.click()
    for (const face of actions) {
      const caption = page.getByTestId('roll-dice-caption')
      await expect(caption).toContainText('Face ' + face + ' of 20')
      await expect(caption).toContainText('Roll Again')
      await expect(die).toBeDisabled()
      await expect(page.getByTestId('rating-view-top')).toHaveCount(0)
    }
    const workspace = page.getByTestId('roll-workspace')
    await expect(workspace).toHaveAttribute('data-roll-settled-face', '2')
    await expect(workspace).toHaveAttribute('data-roll-settled-issue-id', '20')
    await expect(page.getByTestId('rating-view-top')).toBeVisible()
    // The result is an offer first; the reading layout follows "Read it" (#7772).
    await page.getByTestId('read-offer').click()
    await expect(page.getByTestId('rating-region-comic')).toContainText('Stage Comic 2')
    await expect(
      page.getByTestId('rating-region-comic').getByTestId('comic-issue-cover').locator('img'),
    ).toHaveAttribute('src', FIXTURE_COVER_URL)
    expect(writes).toEqual(['POST /api/v2/roll/offer'])
  })
}

test('a pool that matches no die plays the prize wheel and offers the server comic', async ({ page }) => {
  const writes = await open(page, 16, [19, 20, 2])
  await page.getByTestId('main-die-3d').click()
  await expect(page.getByTestId('selection-wheel')).toBeVisible()
  await expect(page.getByTestId('comic-header-title')).toContainText('Stage Comic 2')
  expect(writes).toEqual(['POST /api/v2/roll/offer'])
})

test('a typed Deep Cut landing resolves to the nominated comic, not the action index', async ({ page }) => {
  const writes = await open(page, 10, [20], true)
  await page.getByTestId('main-die-3d').click()
  const workspace = page.getByTestId('roll-workspace')
  await expect(workspace).toHaveAttribute('data-roll-settled-face', '20')
  await expect(workspace).toHaveAttribute('data-roll-settled-issue-id', '20')
  await expect(workspace).toHaveAttribute('data-roll-settled-thread-id', '2')
  await page.getByTestId('read-offer').click()
  await expect(page.getByTestId('rating-region-comic')).toContainText('Stage Comic 2')
  expect(writes).toEqual(['POST /api/v2/roll/offer'])
})

test('clearing an empty filter restores all 20 faces without rolling or changing the die', async ({ page }) => {
  const writes = await open(page, 0, [])
  await expect(page.getByText('Every series is filtered out')).toBeVisible()
  await expect(page.getByTestId('main-die-3d')).toHaveCount(0)
  await page.getByRole('button', { name: 'Clear tag filters' }).first().click()
  await expect(page.getByTestId('roll-candidates-trigger')).toContainText('Comics in this roll (20)')
  await expect(page.locator('[data-smaller-than-die]')).toHaveCount(0)
  expect(writes).toEqual(['PUT /api/v2/roll/tagFilters'])
})

test('a single comic remains directly readable without issuing an offer', async ({ page }) => {
  const writes = await open(page, 1, [])
  await openRollCandidates(page)
  await page.getByRole('button', { name: /Die face 1: Stage Comic 1/ }).click()
  await page.getByTestId('roll-candidate-actions-modal').getByRole('button', { name: 'Read now' }).click()
  await expect(page.getByTestId('direct-read-issue-panel')).toBeVisible()
  expect(writes).toEqual([])
})

test('unmatched issue alerts without settling or rating, then a fresh offer succeeds', async ({ page }) => {
  const writes = await open(page, 20, [2], false, true)
  const die = page.getByTestId('main-die-3d')
  const alert = page.getByRole('alert').filter({ hasText: 'could not be matched to a die face' })
  const workspace = page.getByTestId('roll-workspace')
  await die.click()
  await expect(alert).toBeVisible()
  await expect(alert).toContainText('Please roll again')
  await expect(workspace).not.toHaveAttribute('data-roll-settled-face')
  await expect(page.getByTestId('rating-view-top')).toHaveCount(0)
  await expect(die).toBeEnabled()
  expect(writes).toEqual(['POST /api/v2/roll/offer'])

  await die.click()
  await expect(alert).toHaveCount(0)
  await expect(workspace).toHaveAttribute('data-roll-settled-issue-id', '20')
  await expect(page.getByTestId('rating-view-top')).toBeVisible()
  expect(writes).toEqual(['POST /api/v2/roll/offer', 'POST /api/v2/roll/offer'])
})
