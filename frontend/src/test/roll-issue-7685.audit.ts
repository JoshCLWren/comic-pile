/**
 * #7685 browser audit: a valid session never flashes a signed-out screen.
 *
 * The app is opened on `/` with the real fixture transport and `/auth/me`
 * delayed by two seconds. A paint recorder samples every DOM mutation: the
 * signed-in frame must paint while the probe is pending, and no paint before
 * the Roll stage may carry sign-in copy. The audit project runs this file at
 * 390 px and 1440 px.
 */
import { setTimeout as delayResponse } from 'node:timers/promises'
import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'
import { installFixtures } from './rollStageFixtures'

const AUTH_DELAY_MS = 2000

interface PaintSample {
  /** Sign-in copy is in the document at this paint. */
  signInUi: boolean
  /** The signed-in application frame is mounted at this paint. */
  appFrame: boolean
  /** The Roll stage has painted. */
  rollStage: boolean
}

declare global {
  interface Window {
    __authPending7685?: PaintSample[]
  }
}

/** Record every distinct paint of the frame, sign-in copy and Roll stage. */
async function installPaintRecorder(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const samples: PaintSample[] = []
    window.__authPending7685 = samples
    const signInCopy = /Sign in|Log in/
    const record = () => {
      const text = document.body?.textContent ?? ''
      const sample: PaintSample = {
        signInUi: signInCopy.test(text),
        appFrame: document.querySelector('[data-authenticated-shell]') !== null,
        rollStage: document.querySelector('[data-testid="roll-stage"]') !== null,
      }
      const last = samples[samples.length - 1]
      if (
        last &&
        last.signInUi === sample.signInUi &&
        last.appFrame === sample.appFrame &&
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
  const selectedDie = { value: 20 }
  await installPaintRecorder(page)
  await installFixtures(page, selectedDie, { eligibleCount: 5 })
  // Hold the session answer past the first paints; the fixture transport
  // answers it when the delay ends.
  await page.route('**/api/v2/auth/me', async route => {
    await delayResponse(AUTH_DELAY_MS)
    await route.fallback()
  })

  await page.goto('/', { waitUntil: 'domcontentloaded' })
  await expect(page.getByTestId('roll-stage')).toBeVisible()

  const samples = await page.evaluate(() => window.__authPending7685 ?? [])
  const beforeRollStage = samples.filter(sample => !sample.rollStage)
  // The pending window was actually sampled ...
  expect(beforeRollStage.length).toBeGreaterThan(0)
  // ... the frame painted inside it ...
  expect(beforeRollStage.some(sample => sample.appFrame)).toBe(true)
  // ... and no paint before the Roll stage carried sign-in copy.
  expect(beforeRollStage.filter(sample => sample.signInUi)).toEqual([])

  // DOM order: the frame comes first; the Roll stage only after it.
  const firstFrame = samples.findIndex(sample => sample.appFrame)
  const firstRollStage = samples.findIndex(sample => sample.rollStage)
  expect(firstFrame).toBeGreaterThanOrEqual(0)
  expect(firstFrame).toBeLessThan(firstRollStage)
})
