/**
 * #7626 browser audit: no wrong in-between Roll state.
 *
 * Two named defects: a loading pool rendered as "0 comics / Roll disabled",
 * and a result line that mixed the old face with the new live die while a
 * rating saved. The audit holds `eligible-issue-ids` and `die-state`
 * behind a gate the test releases, records every status/result text the
 * page paints, and then
 * restores a pending roll under a different live die. It must never paint
 * "0 comics", must keep the Roll die enabled while the reads are in flight,
 * and the result line must keep the die that produced its face.
 */
import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'
import { DICE, installFixtures } from './rollStageFixtures'

const VIEWPORTS = [
  { name: 'phone-390x844', width: 390, height: 844 },
  { name: 'desktop-1440x900', width: 1440, height: 900 },
] as const

interface RecordedState {
  /** Test phase the sample was painted in, set from the driver. */
  phase: string
  /** Visible status-line text, or null before the line mounts. */
  status: string | null
  /** Visible roll-result text, or null when the card has none. */
  rollResult: string | null
  /** Whether the primary Roll die was disabled at that paint. */
  dieDisabled: boolean | null
}

declare global {
  interface Window {
    __roll7626?: RecordedState[]
    __roll7626Phase?: string
  }
}

/** Record every distinct paint of the two named lines plus the die's disabled state. */
async function installRecorder(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const samples: RecordedState[] = []
    window.__roll7626 = samples
    let last = ''
    const record = () => {
      const die = document.querySelector('#main-die-3d')
      const sample: RecordedState = {
        phase: window.__roll7626Phase ?? '',
        status: document.querySelector('[data-testid="roll-status-line"]')?.textContent ?? null,
        rollResult: document.querySelector('[data-testid="comic-roll-result"]')?.textContent ?? null,
        dieDisabled: die instanceof HTMLButtonElement ? die.disabled : null,
      }
      const key = JSON.stringify(sample)
      if (key === last) return
      last = key
      samples.push(sample)
    }
    new MutationObserver(record).observe(document, {
      subtree: true,
      childList: true,
      characterData: true,
      attributes: true,
      attributeFilter: ['disabled'],
    })
  })
}

async function setPhase(page: Page, phase: string): Promise<void> {
  await page.evaluate((next) => {
    window.__roll7626Phase = next
  }, phase)
}

async function recorded(page: Page): Promise<RecordedState[]> {
  return page.evaluate(() => window.__roll7626 ?? [])
}

/**
 * Hold both scoped pool reads behind a gate while `latency.on`, and serve
 * the die from one mutable value so a later read can move it under an open
 * result. The test releases each held round explicitly (#7759): a mocked
 * response is released by the test, never by a real sleep, so a slow
 * runner cannot let the reads land before the held state is asserted.
 * Releasing frees the whole round, including a read that arrives just
 * after the release; `arm` starts holding the next round.
 */
async function installLatency(
  page: Page,
  latency: { on: boolean },
  servedDie: { value: number },
): Promise<{ arm: () => void; release: () => void }> {
  let releaseRound: () => void = () => undefined
  let held: Promise<void> | null = new Promise<void>((resolve) => {
    releaseRound = resolve
  })
  const arm = () => {
    held = new Promise<void>((resolve) => {
      releaseRound = resolve
    })
  }
  const release = () => {
    const releaseHeld = releaseRound
    held = null
    releaseHeld()
  }
  await page.route('**/api/v2/roll/eligible-issue-ids', async (route) => {
    if (latency.on && held) await held
    return route.fallback()
  })
  await page.route('**/api/v2/roll/die-state', async (route) => {
    if (latency.on && held) await held
    return route.fulfill({
      json: { die: servedDie.value, default_die: 6, ladder: [...DICE], last_roll: null },
    })
  })
  return { arm, release }
}

for (const viewport of VIEWPORTS) {
  test(`#7626 never paints a wrong in-between Roll state at ${viewport.name}`, async ({ page }) => {
    const latency = { on: true }
    const servedDie = { value: 20 }
    await installRecorder(page)
    await installFixtures(page, servedDie, { eligibleCount: 5 })
    const gate = await installLatency(page, latency, servedDie)
    await page.setViewportSize(viewport)
    await page.goto('/', { waitUntil: 'domcontentloaded' })

    // First load with both scoped reads held: a loading surface until the
    // real count arrives, never a zero.
    await setPhase(page, 'first-load')
    // Both reads are held: the die is already on screen and actionable
    // before the count can arrive, and no zero was painted meanwhile.
    await expect(page.locator('#main-die-3d')).toBeVisible()
    gate.release()
    await expect(page.getByTestId('roll-status-line')).toContainText('5 comics in the pool', {
      timeout: 15_000,
    })
    await expect(page.locator('#main-die-3d')).toBeEnabled()

    // A committed die write refetches both reads. While they are held the die
    // stays actionable and the line keeps the last named count.
    await setPhase(page, 'refetch')
    gate.arm()
    const eligibleRequest = page.waitForRequest((request) =>
      request.url().includes('/roll/eligible-issue-ids'),
    )
    await page.getByTestId('roll-die-size-trigger').click()
    await page.getByRole('menuitemradio', { name: 'd12', exact: true }).click()
    // The fixture reads this value when the delayed request finally answers.
    servedDie.value = 12
    await eligibleRequest
    // The refetch is held at the gate, so the updating state must paint
    // and stay until the test releases it: wait for that state itself.
    await expect(page.getByTestId('roll-status-updating')).toBeVisible()
    await expect(page.locator('#main-die-3d')).toBeEnabled()
    await expect(page.getByTestId('roll-status-line')).toContainText('5 comics in the pool')
    gate.release()
    await expect(page.getByTestId('roll-status-updating')).toBeHidden({ timeout: 15_000 })

    // Roll at d12, then restore the pending result under a d20 live die: the
    // dying roll's face and die must stay one object.
    latency.on = false
    await setPhase(page, 'roll')
    await page.locator('#main-die-3d').click()
    await expect(page.getByTestId('comic-header-title')).toContainText('Stage Comic 1', {
      timeout: 15_000,
    })
    await expect(page.getByTestId('comic-roll-result')).toContainText('Rolled 1 of d12')

    servedDie.value = 20
    await setPhase(page, 'reload')
    await page.reload({ waitUntil: 'domcontentloaded' })
    await expect(page.getByTestId('comic-roll-result')).toContainText('Rolled 1 of d12', {
      timeout: 15_000,
    })
    await expect(page.getByTestId('comic-roll-result')).not.toContainText('d20')

    const samples = await recorded(page)
    // Unknown was never painted as zero (a bare 0, not the 0 inside "20").
    expect(samples.filter((sample) => /(?:^|\s)0 comics/.test(sample.status ?? ''))).toEqual([])
    // Loading a count never disabled the one Roll action (no roll is in
    // flight in these phases, so a disabled die is the defect).
    expect(
      samples.filter(
        (sample) =>
          (sample.phase === 'refetch' || sample.phase === 'reload') && sample.dieDisabled === true,
      ),
    ).toEqual([])
    // The result line never borrowed the live die: it only ever named d12.
    const resultTexts = samples
      .map((sample) => sample.rollResult)
      .filter((text): text is string => text != null)
    expect(resultTexts.some((text) => text.includes('Rolled 1 of d12'))).toBe(true)
    expect(resultTexts.filter((text) => text.includes('of d20'))).toEqual([])
  })
}
