/**
 * #7519 browser audit: Roll Again must switch the whole result screen to the
 * new offer, never pairing the new comic's title with the previous issue's
 * identity or letting a result-screen action write to the previous issue.
 *
 * The real app runs on deterministic fixtures. Every `POST /api/v2/roll/offer`
 * is held for 2 s, and B's ComicVine identity read is held longer so any
 * stale-identity frame is observable. The first offer is Daredevil #174
 * (issue 10, ComicVine #21508); Roll Again answers Void Rivals #3 (issue 20,
 * ComicVine #99003). While pending the old result must be hidden and inert;
 * right after B arrives its header must never show #21508, and Mark read & save
 * must PATCH issue 20 only.
 */
import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'
import { openRollPage } from './rollStageFixtures'
import { gateRollOffers } from './gatedRollOffers'

const OFFER_DELAY_MS = 2000
const VIEWPORTS = [
  { name: 'phone-390x844', width: 390, height: 844 },
  { name: 'desktop-1440x900', width: 1440, height: 900 },
] as const

interface RollFrameSample {
  at: number
  title: string
  comicVineId: string | null
  stageHidden: boolean
  stageInert: boolean
  saveVisible: boolean
  saveClickable: boolean
  saveDisabled: boolean
  mappingClickable: boolean
}

interface RollAuditState {
  frames: RollFrameSample[]
  patches: string[]
  identityRequests: string[]
}

declare global {
  interface Window {
    /** In-page audit timeline read back after the roll (#7519). */
    __roll7519?: RollAuditState
  }
}

/** Track frames, PATCH targets and identity reads inside the page. */
async function installAuditMonitor(page: Page): Promise<void> {
  await page.evaluate(() => {
    const state: RollAuditState = { frames: [], patches: [], identityRequests: [] }
    window.__roll7519 = state
    const open = XMLHttpRequest.prototype.open
    XMLHttpRequest.prototype.open = function patchedOpen(
      this: XMLHttpRequest,
      ...args: [method: string, url: string | URL, async?: boolean, username?: string | null, password?: string | null]
    ): void {
      const [method, url] = args
      const href = String(url)
      if (method.toUpperCase() === 'PATCH' && /\/api\/v2\/issues\/\d+$/.test(href)) {
        state.patches.push(href)
      }
      if (href.includes('/api/v2/comicvine/issues/') && href.endsWith('/identity')) {
        state.identityRequests.push(href)
      }
      open.call(this, method, url, args[2] ?? true, args[3], args[4])
    }
    const isClickable = (element: Element | null): boolean => {
      if (!(element instanceof HTMLElement)) return false
      if (element.closest('[inert]') != null) return false
      if (!element.checkVisibility()) return false
      const rect = element.getBoundingClientRect()
      if (rect.width <= 0 || rect.height <= 0) return false
      const hit = document.elementFromPoint(rect.x + rect.width / 2, rect.y + rect.height / 2)
      return hit != null && (hit === element || element.contains(hit))
    }
    const sample = () => {
      const title = document.querySelector('[data-testid="comic-header-title"]')?.textContent ?? ''
      const ratingView = document.querySelector('[data-testid="rating-view-top"]')
      const text = ratingView?.textContent ?? ''
      const comicVineId = /COMICVINE\s+#(\d+)/i.exec(text)?.[1] ?? null
      const stage = document.querySelector('[data-testid="roll-rate-stage"]')
      const save = document.querySelector('[data-testid="save-and-continue"]')
      const mappingControls = Array.from(
        document.querySelectorAll('[data-testid="comic-header-controls"] button, [data-testid="comic-header-controls"] a'),
      )
      state.frames.push({
        at: performance.now(),
        title,
        comicVineId,
        stageHidden: stage?.hasAttribute('hidden') ?? false,
        stageInert: stage?.hasAttribute('inert') ?? false,
        saveVisible: Boolean(save && save.getClientRects().length > 0 && save.checkVisibility()),
        saveClickable: isClickable(save),
        saveDisabled: save?.hasAttribute('disabled') ?? false,
        mappingClickable: mappingControls.some((control) => isClickable(control)),
      })
      requestAnimationFrame(sample)
    }
    requestAnimationFrame(sample)
  })
}

for (const viewport of VIEWPORTS) {
  test(`#7519 Roll Again binds the result screen and save to the new offer at ${viewport.name}`, async ({ page }) => {
    await page.clock.install()
    await openRollPage(page, viewport, { value: 6 }, {
      offers: [
        {
          threadId: 1,
          issueId: 10,
          title: 'Daredevil',
          issueNumber: '174',
          result: 1,
          dieSize: 6,
          explanation: 'Daredevil #174 is next in your queue.',
        },
        {
          threadId: 2,
          issueId: 20,
          title: 'Void Rivals',
          issueNumber: '3',
          result: 2,
          dieSize: 8,
          snoozedCount: 1,
          explanation: 'Void Rivals #3 is next in your queue.',
        },
      ],
      identityByIssue: {
        10: { threadId: 1, title: 'Daredevil', comicVineIssueId: '21508' },
        20: { threadId: 2, title: 'Void Rivals', comicVineIssueId: '99003' },
      },
    })

    const [firstOffer, reroll] = await gateRollOffers(page, 2)
    // Hold B's identity until the test has inspected the new title with no stale identity.
    let releaseIdentity!: () => void
    const identityGate = new Promise<void>(resolve => { releaseIdentity = resolve })
    await page.route('**/api/v2/comicvine/issues/20/identity', async route => {
      await identityGate
      await route.fallback()
    })
    // Roll A: Daredevil #174 with ComicVine #21508.
    try {
      await page.locator('#main-die-3d').click()
      await firstOffer.requested
      await page.clock.fastForward(OFFER_DELAY_MS)
    } finally {
      firstOffer.release()
      // Resume so post-response timers/RAF fire when the real fallback response arrives.
      await page.clock.resume()
    }
    await expect(page.getByTestId('comic-header-title')).toContainText('Daredevil', { timeout: 15000 })
    await page.getByRole('button', { name: 'Manage', exact: true }).click()
    const providerA = page.getByRole('menuitem', { name: 'View on ComicVine' })
    await expect(providerA).toBeVisible()
    await expect(providerA).toHaveAttribute('href', /4000-21508/)
    await page.keyboard.press('Escape')

    await page.getByRole('button', { name: 'Read it', exact: true }).click()
    // Pick a rating so Save is actually enabled going into Roll Again.
    await page.locator('#rating-input').press('ArrowRight')
    await expect(page.getByTestId('save-and-continue')).toBeEnabled()
    await installAuditMonitor(page)

    // Keep B's offer pending until all old-result assertions have run.
    try {
      await page.getByTestId('reroll-offer').click()
      await reroll.requested
      await page.clock.fastForward(OFFER_DELAY_MS)
      // While the 2 s offer is in flight: the old result is hidden and inert,
      // and neither Save nor the mapping controls can be clicked.
      await expect(page.getByTestId('roll-rate-stage')).toBeHidden()
      const pending = await page.evaluate(() => {
        const stage = document.querySelector('[data-testid="roll-rate-stage"]')
        const save = document.querySelector('[data-testid="save-and-continue"]')
        const saveRect = save?.getBoundingClientRect()
        const saveHit = saveRect != null && saveRect.width > 0 && saveRect.height > 0
          ? document.elementFromPoint(saveRect.x + saveRect.width / 2, saveRect.y + saveRect.height / 2)
          : null
        const mappingControls = Array.from(
          document.querySelectorAll('[data-testid="comic-header-controls"] button, [data-testid="comic-header-controls"] a'),
        )
        const mappingClickable = mappingControls.some((control) => {
          const rect = control.getBoundingClientRect()
          if (rect.width <= 0 || rect.height <= 0 || control.closest('[inert]') != null) return false
          const hit = document.elementFromPoint(rect.x + rect.width / 2, rect.y + rect.height / 2)
          return hit != null && (hit === control || control.contains(hit))
        })
        return {
          stageHidden: stage?.hasAttribute('hidden') ?? false,
          stageInert: stage?.hasAttribute('inert') ?? false,
          saveRect: saveRect == null ? null : { width: saveRect.width, height: saveRect.height },
          saveClickable: saveHit != null && save != null && (saveHit === save || save.contains(saveHit)),
          mappingClickable,
          patches: window.__roll7519?.patches ?? [],
          title: document.querySelector('[data-testid="comic-header-title"]')?.textContent ?? '',
        }
      })
      expect(pending.stageHidden).toBe(true)
      expect(pending.stageInert).toBe(true)
      expect(pending.saveClickable).toBe(false)
      expect(pending.mappingClickable).toBe(false)
      expect(pending.saveRect?.width ?? 0).toBe(0)
      expect(pending.saveRect?.height ?? 0).toBe(0)
      expect(pending.patches).toEqual([])
      expect(pending.title).toContain('Daredevil')

    } finally {
      reroll.release()
      // Resume so post-response timers/RAF fire when the real fallback response arrives.
      await page.clock.resume()
    }

    try {
      // B arrives: right away the title is Void Rivals and the header must not
      // still carry A's ComicVine id.
      await expect(page.getByTestId('comic-header-title')).toContainText('Void Rivals', { timeout: 15000 })
      await expect(page.getByTestId('roll-rate-stage')).toBeVisible()
      await expect(page.getByTestId('roll-rate-stage')).not.toHaveAttribute('inert')
      const arrived = await page.evaluate(() => {
        const view = document.querySelector('[data-testid="rating-view-top"]')
        return {
          title: document.querySelector('[data-testid="comic-header-title"]')?.textContent ?? '',
          text: view?.textContent ?? '',
        }
      })
      expect(arrived.title).toContain('Void Rivals')
      expect(arrived.text).not.toContain('COMICVINE #21508')
      expect(arrived.text).not.toContain('Daredevil')

    } finally {
      releaseIdentity()
    }

    // B's own identity renders once its held read answers.
    await page.getByRole('button', { name: 'Manage', exact: true }).click()
    const providerB = page.getByRole('menuitem', { name: 'View on ComicVine' })
    await expect(providerB).toBeVisible()
    await expect(providerB).toHaveAttribute('href', /4000-99003/)
    await page.keyboard.press('Escape')

    // Real-screen geometry is usable at this viewport.
    await page.getByRole('button', { name: 'Read it', exact: true }).click()
    const save = page.getByTestId('save-and-continue')
    await expect(save).toBeVisible()
    const saveBox = await save.boundingBox()
    expect(saveBox).not.toBeNull()
    expect(saveBox!.width).toBeGreaterThan(40)
    expect(saveBox!.height).toBeGreaterThan(30)
    expect(saveBox!.x).toBeGreaterThanOrEqual(-1)
    expect(saveBox!.x + saveBox!.width).toBeLessThanOrEqual(viewport.width + 1)
    const ratingBox = await page.locator('#rating-input').boundingBox()
    expect(ratingBox).not.toBeNull()
    expect(ratingBox!.width).toBeGreaterThan(40)

    // Pick and save right on the new result: the write names issue 20 only.
    await page.locator('#rating-input').press('ArrowRight')
    await expect(save).toBeEnabled()
    const patchRequest = page.waitForRequest((request) =>
      request.method() === 'PATCH' && /\/api\/v2\/issues\/\d+$/.test(new URL(request.url()).pathname),
    )
    await save.click()
    const patch = await patchRequest
    expect(new URL(patch.url()).pathname).toBe('/api/v2/issues/20')
    // SAFETY: the native issue rate endpoint always posts this JSON body shape.
    const patchBody = patch.postDataJSON() as { rating?: number; source?: string; status?: string }
    expect(patchBody).toMatchObject({ status: 'read', source: 'roll_offer' })
    expect(patchBody.rating ?? 0).toBeGreaterThan(0)

    const audit = await page.evaluate(() => window.__roll7519)
    expect(audit).toBeDefined()
    expect(audit!.patches).toEqual(['/api/v2/issues/20'])
    expect(audit!.patches).not.toContain('/api/v2/issues/10')
    expect(audit!.identityRequests.some((request) => request.includes('/issues/20/identity'))).toBe(true)
    // No sampled frame ever paired B's title with A's ComicVine id.
    const mismatched = audit!.frames.filter((frame) =>
      frame.title.includes('Void Rivals') && frame.comicVineId === '21508',
    )
    expect(mismatched).toEqual([])
    // B's real screen did render with its own id.
    expect(audit!.frames.some((frame) =>
      frame.title.includes('Void Rivals') && frame.comicVineId === '99003',
    )).toBe(true)
    // While pending, no sampled frame exposed clickable result controls.
    const pendingFrames = audit!.frames.filter((frame) =>
      frame.stageHidden || frame.stageInert,
    )
    expect(pendingFrames.length).toBeGreaterThan(0)
    for (const frame of pendingFrames) {
      expect(frame.saveClickable).toBe(false)
      expect(frame.mappingClickable).toBe(false)
    }
    // Pending frames still on the old result keep A's identity, never B's title.
    for (const frame of audit!.frames.filter((sample) => sample.stageHidden)) {
      expect(frame.title).not.toContain('Void Rivals')
      expect(frame.comicVineId).not.toBe('99003')
    }
  })
}
