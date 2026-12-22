/**
 * #7685 browser audit: a valid session never flashes a signed-out screen.
 *
 * The app is opened at 390 px with the real fixture transport and the
 * `/auth/me` sign-in check is held open by the test until it releases the
 * gate. A paint recorder samples every DOM mutation: the signed-in frame must
 * paint while the check is pending, and no paint before the Roll stage may
 * carry sign-in copy or mount the public layout. No timer or sleep decides
 * the pending window.
 */
import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'
import { installFixtures } from './rollStageFixtures'

const PHONE_VIEWPORT = { width: 390, height: 844 }

interface PaintSample {
  /** Sign-in copy is in the document at this paint. */
  signInUi: boolean
  /** The signed-in application frame is mounted at this paint. */
  appFrame: boolean
  /** The public (signed-out) layout is mounted at this paint. */
  publicShell: boolean
  /** The Roll stage has painted. */
  rollStage: boolean
}

declare global {
  interface Window {
    __authPendingShell?: PaintSample[]
  }
}

/** Record every distinct paint of the frame, sign-in copy and Roll stage. */
async function installPaintRecorder(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const samples: PaintSample[] = []
    window.__authPendingShell = samples
    const signInCopy = /Checking authentication|Sign in|Log in/
    const record = () => {
      const text = document.body?.textContent ?? ''
      const sample: PaintSample = {
        signInUi: signInCopy.test(text),
        appFrame: document.querySelector('[data-authenticated-shell]') !== null,
        publicShell: document.querySelector('[data-public-shell]') !== null,
        rollStage: document.querySelector('[data-testid="roll-stage"]') !== null,
      }
      const last = samples[samples.length - 1]
      if (
        last &&
        last.signInUi === sample.signInUi &&
        last.appFrame === sample.appFrame &&
        last.publicShell === sample.publicShell &&
        last.rollStage === sample.rollStage
      ) {
        return
      }
      samples.push(sample)
    }
    new MutationObserver(record).observe(document, {
      subtree: true,
      childList: true,
      characterData: true,
    })
  })
}

test('#7685 a pending session probe paints the app frame, never sign-in copy', async ({ page }) => {
  let releaseAuth!: () => void
  const authGate = new Promise<void>(resolve => { releaseAuth = resolve })
  const selectedDie = { value: 20 }
  await page.setViewportSize(PHONE_VIEWPORT)
  await installPaintRecorder(page)
  await installFixtures(page, selectedDie, { eligibleCount: 5 })
  // Hold the sign-in check open until this test releases it, then let the
  // fixture transport answer it. No sleep or timeout decides the window.
  await page.route('**/api/v2/auth/me', async route => {
    await authGate
    await route.fallback()
  })

  try {
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    // The signed-in frame paints while the session answer is still held.
    await expect(page.locator('[data-authenticated-shell]')).toBeVisible()
    expect(await page.locator('[data-public-shell]').count()).toBe(0)
    const pendingSamples = await page.evaluate(() => window.__authPendingShell ?? [])
    expect(pendingSamples.length).toBeGreaterThan(0)
    expect(pendingSamples.some(sample => sample.appFrame)).toBe(true)
    expect(pendingSamples.some(sample => sample.publicShell)).toBe(false)
    expect(pendingSamples.some(sample => sample.rollStage)).toBe(false)
    expect(pendingSamples.filter(sample => sample.signInUi)).toEqual([])
  } finally {
    releaseAuth()
  }

  await expect(page.getByTestId('roll-stage')).toBeVisible()

  const samples = await page.evaluate(() => window.__authPendingShell ?? [])
  const beforeRollStage = samples.filter(sample => !sample.rollStage)
  // The pending window was actually sampled ...
  expect(beforeRollStage.length).toBeGreaterThan(0)
  // ... the frame painted inside it ...
  expect(beforeRollStage.some(sample => sample.appFrame)).toBe(true)
  // ... the public layout never mounted ...
  expect(beforeRollStage.some(sample => sample.publicShell)).toBe(false)
  // ... and no paint before the Roll stage carried sign-in copy.
  expect(beforeRollStage.filter(sample => sample.signInUi)).toEqual([])

  // DOM order: the frame comes first; the Roll stage only after it.
  const firstFrame = samples.findIndex(sample => sample.appFrame)
  const firstRollStage = samples.findIndex(sample => sample.rollStage)
  expect(firstFrame).toBeGreaterThanOrEqual(0)
  expect(firstFrame).toBeLessThan(firstRollStage)
})
