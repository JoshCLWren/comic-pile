/**
 * Issue #6795: a real authenticated Roll lands on the Finish Him! face.
 *
 * Setup runs through the real API and the thread detail page: the target
 * series is started (all but its last issue read) and the reader marks its
 * publishing run finished with the "This series has finished publishing"
 * checkbox. On a d4 with two comics the plan is two comic faces, one Deep
 * Cut and one Finish Him! (no Roll Again faces), so every physical landing
 * resolves and the Finish Him! face is one of four equally likely
 * landings. The spec rolls through the real die, cancelling each
 * non-Finish landing back to the idle die, until the offer's resolving
 * face is the Finish Him! face, then asserts the exact comic revealed
 * in the rating view. The attempt cap only bounds that geometric wait:
 * at one-in-four per roll, forty rolls fail to land with
 * probability (3/4)^40.
 *
 * Inventory: ROLL-023
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import {
  authHeaders,
  createThread,
  dismissRollNudgeIfPresent,
  gotoRollPage,
  waitForRollPageReady,
} from './helpers'

const TARGET_TITLE = 'Finish Him Target'
const COMPANION_TITLE = 'Roll Pool Companion'
const MAX_ROLLS = 40

type EligibleFace = {
  number: number
  kind: string
  thread_id?: number
  issue_id?: number
  reason?: string
}

type OfferPayload = {
  thread_id?: number | null
  issue_id?: number | null
  resolving_face?: number
}

async function markAllButLastIssueRead(page: Page, threadId: number): Promise<void> {
  const headers = await authHeaders(page)
  const listResponse = await page.request.get(`/api/v2/threads/${threadId}/issues?page_size=100`, { headers })
  expect(listResponse.ok(), await listResponse.text()).toBeTruthy()
  // SAFETY: the thread issues list contract returns ordered issue rows with ids.
  const data = (await listResponse.json()) as { issues: Array<{ id: number; issue_number: string }> }
  const ordered = [...data.issues].sort(
    (a, b) => Number(a.issue_number) - Number(b.issue_number),
  )
  expect(ordered.length).toBeGreaterThanOrEqual(2)
  for (const issue of ordered.slice(0, -1)) {
    const marker = await page.request.post(`/api/v2/issues/${issue.id}/read-markers`, { headers })
    expect(marker.ok(), await marker.text()).toBeTruthy()
  }
}

async function rollUntilFinishHim(
  page: Page,
  finishFaceNumber: number,
): Promise<OfferPayload> {
  const rollOnce = async (trigger: () => Promise<void>): Promise<OfferPayload> => {
    const offerResponse = page.waitForResponse(
      (response) =>
        response.request().method() === 'POST'
        && new URL(response.url()).pathname.endsWith('/roll/offer'),
    )
    await trigger()
    const response = await offerResponse
    expect(response.ok(), await response.text()).toBeTruthy()
    await page.getByRole('button', { name: 'Read it', exact: true }).click()
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 20000 })
    // SAFETY: the native roll offer response carries the resolving face and
    // the exact comic it resolved to.
    return (await response.json()) as OfferPayload
  }

  let payload = await rollOnce(() => page.locator('#main-die-3d').click())
  for (let attempt = 1; attempt < MAX_ROLLS && payload.resolving_face !== finishFaceNumber; attempt += 1) {
    // Cancel returns to the idle die with the same frozen pool; the
    // rating view's Roll again instead draws a different comic, which
    // would leave the Finish Him! face behind.
    await page.getByTestId('cancel-roll').click()
    await expect(page.locator('#main-die-3d')).toBeVisible({ timeout: 15000 })
    payload = await rollOnce(() => page.locator('#main-die-3d').click())
  }
  return payload
}

test('a marked finished run lands on Finish Him! and reveals its exact comic (#6795)', async ({ authenticatedPage }, testInfo) => {
  testInfo.setTimeout(240_000)
  const page = authenticatedPage

  const target = await createThread(page, {
    title: TARGET_TITLE,
    issues_remaining: 3,
    total_issues: 3,
  })
  const companion = await createThread(page, {
    title: COMPANION_TITLE,
    issues_remaining: 2,
    total_issues: 2,
  })
  await markAllButLastIssueRead(page, target.id)
  await markAllButLastIssueRead(page, companion.id)

  // Mark the run finished through the reader-facing checkbox, then prove
  // the mark persisted on the backend before rolling.
  await page.goto(`/thread/${target.id}`, { waitUntil: 'domcontentloaded' })
  const finishedMark = page.getByRole('checkbox', { name: 'This series has finished publishing' })
  await expect(finishedMark).toBeVisible()
  await expect(finishedMark).not.toBeChecked()
  // The checkbox is controlled by the thread query, so it flips only once
  // the PATCH response patches the detail cache; click, then poll for it.
  await finishedMark.click()
  await expect(finishedMark).toBeChecked({ timeout: 15000 })

  const headers = await authHeaders(page)
  const threadResponse = await page.request.get(`/api/v2/threads/${target.id}`, { headers })
  expect(threadResponse.ok(), await threadResponse.text()).toBeTruthy()
  // SAFETY: the thread detail contract carries the finished-publishing mark.
  const threadDetail = (await threadResponse.json()) as { publishing_run_complete?: boolean }
  expect(threadDetail.publishing_run_complete).toBe(true)

  // Special faces are off until the reader turns them on (#7528).
  const preference = await page.request.patch('/api/v2/users/me/preferences', {
    headers: await authHeaders(page),
    data: { special_faces_enabled: true },
  })
  expect(preference.ok(), await preference.text()).toBeTruthy()

  // Roll on a d4: two comics, one Deep Cut, one Finish Him!, no Roll Again.
  await gotoRollPage(page)
  await waitForRollPageReady(page)
  await dismissRollNudgeIfPresent(page)
  // #6937: the header size selector is one current-size menu trigger whose
  // choices are menuitemradio entries.
  await page.getByTestId('roll-die-size-trigger').click()
  await page.getByRole('menuitemradio', { name: 'd4', exact: true }).click()
  await expect(page.getByTestId('roll-die-size-trigger')).toHaveAttribute(
    'aria-label',
    'Current die d4',
    { timeout: 15000 },
  )

  const eligibleResponse = await page.request.get('/api/v2/roll/eligible-issue-ids', { headers })
  expect(eligibleResponse.ok(), await eligibleResponse.text()).toBeTruthy()
  // SAFETY: the eligible read carries the typed face plan for this die.
  const eligible = (await eligibleResponse.json()) as {
    face_plan?: { faces?: EligibleFace[] }
  }
  const faces = eligible.face_plan?.faces ?? []
  expect(faces.map((face) => face.kind)).toEqual(['comic', 'comic', 'deep_cut', 'finish_him'])
  const finishFace = faces.find((face) => face.kind === 'finish_him')
  expect(finishFace).toBeDefined()
  expect(finishFace?.thread_id).toBe(target.id)
  expect(finishFace?.reason).toBe('1 issue left')
  const finishIssueId = finishFace?.issue_id
  expect(finishIssueId).toBeDefined()

  const payload = await rollUntilFinishHim(page, finishFace?.number ?? -1)
  expect(payload.resolving_face).toBe(finishFace?.number)
  expect(payload.thread_id).toBe(target.id)
  expect(payload.issue_id).toBe(finishIssueId)

  // The exact comic the Finish Him! face names is revealed in Rate.
  await expect(page.getByTestId('comic-header-title')).toContainText(TARGET_TITLE)
  await expect(page.getByTestId('comic-header-title')).toContainText('#3')
})
