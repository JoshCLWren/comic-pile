/**
 * Issue #6793: a real authenticated Roll Again landing plays on the Roll page.
 *
 * Setup runs through the real API against the lane backend: two fresh series
 * on a d6 give the typed plan two comic faces, one Deep Cut and three Roll
 * Again faces (no Finish Him! candidate exists), so a commanded offer whose
 * `face_landings` contain a Roll Again face must announce that face on the
 * lower third, keep the die guarded, issue exactly one offer POST, and only
 * then reveal the exact comic named by the offer response in Rate. Each
 * activation that resolves without a Roll Again landing is cancelled back to
 * the idle die with the same frozen pool; the attempt cap only bounds that
 * wait (a Roll Again landing occurs on half of all offers on this plan).
 *
 * Inventory: ROLL-022
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import {
  authHeaders,
  createThread,
  dismissRollNudgeIfPresent,
  gotoRollPage,
  startRequestLedger,
  waitForRollPageReady,
} from './helpers'

declare global {
  interface Window {
    rollAgainCaptions?: string[]
  }
}

const ALPHA_TITLE = 'Roll Again Alpha'
const BETA_TITLE = 'Roll Again Beta'
const MAX_ATTEMPTS = 40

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
  issue_number?: string | null
  result?: number
  face_landings?: number[]
  resolving_face?: number
  direct_face?: number
}

/** Record every Roll Again lower-third caption the page actually paints. */
async function recordRollAgainCaptions(page: Page): Promise<void> {
  await page.evaluate(() => {
    window.rollAgainCaptions = []
    const capture = () => {
      const text = document.querySelector('[data-testid="roll-dice-caption"]')?.textContent ?? ''
      if (!text.includes('Roll Again')) return
      const captions = window.rollAgainCaptions ?? []
      captions.push(text)
      window.rollAgainCaptions = captions
    }
    const observer = new MutationObserver(capture)
    observer.observe(document.body, { childList: true, subtree: true, characterData: true, attributes: true })
    capture()
  })
}

test('a commanded Roll Again landing announces, then reveals the exact final comic (#6793)', async ({ authenticatedPage }, testInfo) => {
  testInfo.setTimeout(300_000)
  const page = authenticatedPage

  const alpha = await createThread(page, { title: ALPHA_TITLE, issues_remaining: 2, total_issues: 2 })
  const beta = await createThread(page, { title: BETA_TITLE, issues_remaining: 2, total_issues: 2 })
  const titleByThreadId = new Map<number, string>([
    [alpha.id, ALPHA_TITLE],
    [beta.id, BETA_TITLE],
  ])

  // Special faces are off until the reader turns them on (#7528).
  const preference = await page.request.patch('/api/v2/users/me/preferences', {
    headers: await authHeaders(page),
    data: { special_faces_enabled: true },
  })
  expect(preference.ok(), await preference.text()).toBeTruthy()

  await gotoRollPage(page)
  await waitForRollPageReady(page)
  await dismissRollNudgeIfPresent(page)
  await page.getByTestId('roll-die-size-trigger').click()
  await page.getByRole('menuitemradio', { name: 'd6', exact: true }).click()
  await expect(page.getByTestId('roll-die-size-trigger')).toHaveAttribute(
    'aria-label',
    'Current die d6',
    { timeout: 15000 },
  )

  const headers = await authHeaders(page)
  const eligibleResponse = await page.request.get('/api/v2/roll/eligible-issue-ids', { headers })
  expect(eligibleResponse.ok(), await eligibleResponse.text()).toBeTruthy()
  // SAFETY: the eligible read carries the typed face plan for this die.
  const eligible = (await eligibleResponse.json()) as {
    face_plan?: { die?: number; faces?: EligibleFace[] }
  }
  const faces = eligible.face_plan?.faces ?? []
  expect(eligible.face_plan?.die).toBe(6)
  expect(faces.map((face) => face.kind)).toEqual([
    'comic', 'comic', 'deep_cut', 'roll_again', 'roll_again', 'roll_again',
  ])
  const comicThreadIds = faces.slice(0, 2).map((face) => face.thread_id)
  expect(comicThreadIds).toContain(alpha.id)
  expect(comicThreadIds).toContain(beta.id)
  const deepCut = faces.find((face) => face.kind === 'deep_cut')
  expect(deepCut?.reason).toBe('waiting longest to start')
  const rollAgainFaces = new Set(faces.filter((face) => face.kind === 'roll_again').map((face) => face.number))
  expect(rollAgainFaces.size).toBe(3)

  const ledger = startRequestLedger(page)
  const die = page.getByTestId('main-die-3d')
  await expect(die).toBeEnabled()

  let settled: OfferPayload | null = null
  let rollAgainLanding: number | null = null
  let rollPostsBefore = 0
  let offersBefore = 0
  let finalCaptionsBefore = 0
  // Start recording captions before any die clicks
  await recordRollAgainCaptions(page)
  for (let attempt = 0; attempt < MAX_ATTEMPTS && settled == null; attempt += 1) {
    const offerResponse = page.waitForResponse(
      (response) =>
        response.request().method() === 'POST'
        && new URL(response.url()).pathname.endsWith('/roll/offer'),
    )
    rollPostsBefore = ledger.count('POST', '/api/v2/roll')
    offersBefore = ledger.count('POST', '/api/v2/roll/offer')
    // Record caption count before this die click to scope to the final activation
    finalCaptionsBefore = await page.evaluate(() => window.rollAgainCaptions?.length ?? 0)
    await die.click()
    const response = await offerResponse
    expect(response.ok(), await response.text()).toBeTruthy()
    // SAFETY: the native roll offer response carries the commanded sequence
    // and the exact comic it resolved to.
    const payload = (await response.json()) as OfferPayload
    const commanded = (payload.face_landings ?? []).find((face) => rollAgainFaces.has(face)) ?? null
    if (commanded != null) {
      // The sequence is still playing: the die stays guarded and Rate has not
      // opened ahead of the resolving face.
      await expect(die).toBeDisabled()
      await expect(page.locator('#rating-input')).toHaveCount(0)
      settled = payload
      rollAgainLanding = commanded
      // rollAgainLanding is now set, and finalCaptionsBefore has the count
      // before this Roll Again sequence's die click
    } else {
      await expect(page.getByTestId('read-offer')).toBeVisible({ timeout: 20000 })
      await page.getByTestId('cancel-roll').click()
      await expect(page.getByTestId('main-die-3d')).toBeVisible({ timeout: 15000 })
      continue
    }
  }

  expect(settled, 'an offer commanding a Roll Again landing within the attempt cap').not.toBeNull()
  expect(rollAgainLanding).not.toBeNull()
  // SAFETY: settled is assigned only the parsed OfferPayload from this test's
  // own roll offer response, and the assertion above proves it was set; the
  // cast drops just the loop's null sentinel for this local read.
  const payload = settled as OfferPayload
  const expectedTitle = titleByThreadId.get(payload.thread_id ?? -1)
  expect(expectedTitle).toBeDefined()
  expect(payload.issue_number).toBeTruthy()

  // Exactly one offer POST for the whole activation, and no other Roll write
  // (no snooze, no die command) rode along with the automatic reroll.
  expect(ledger.count('POST', '/api/v2/roll/offer') - offersBefore).toBe(1)
  expect(ledger.count('POST', '/api/v2/roll') - rollPostsBefore).toBe(1)

  // The exact comic the offer named is the one revealed in Rate: its direct
  // comic face on the plan, its issue, and the settled-face identity.
  const directFace = faces.find(
    (face) => face.kind === 'comic' && face.thread_id === payload.thread_id,
  )?.number
  expect(payload.direct_face).toBe(directFace)
  expect(payload.resolving_face).toBeGreaterThanOrEqual(1)
  const workspace = page.getByTestId('roll-workspace')
  await expect(workspace).toHaveAttribute('data-roll-settled-face', String(payload.resolving_face))
  await expect(workspace).toHaveAttribute('data-roll-settled-issue-id', String(payload.issue_id))
  await expect(workspace).toHaveAttribute('data-roll-settled-thread-id', String(payload.thread_id))

  // The commanded Roll Again face was announced on the lower third on the way.
  // The announcement waits for the die to land, so read the captions recorded
  // during the final activation only after the pick is revealed.
  const announced = await page.evaluate(() => window.rollAgainCaptions ?? [])
  const finalCaptions = announced.slice(finalCaptionsBefore)
  expect(finalCaptions.some((text) => text.includes(`Face ${rollAgainLanding} of 6`))).toBe(true)

  // SAFETY: titleByThreadId is a Map<number, string> seeded only with ALPHA_TITLE
  // and BETA_TITLE, and the assertion above proves the lookup is present; the
  // cast drops only Map.get's undefined for this expectation.
  await expect(page.getByTestId('comic-header-title')).toContainText(expectedTitle as string)
  await expect(page.getByTestId('comic-header-title')).toContainText(`#${payload.issue_number}`)
})
