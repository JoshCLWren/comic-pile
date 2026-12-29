import { gateRollOffers } from './gatedRollOffers'
import { expect, test } from './fixtures'
import { openRollPage } from './rollStageFixtures'
import { warnWhenSlow } from './warnWhenSlow'

for (const viewport of [
  { name: 'phone', width: 390, height: 844 },
  { name: 'desktop', width: 1440, height: 900 },
]) {
  test(`#7520 old result cannot receive focus during reroll at ${viewport.width}px`, async ({ page }) => {
    const [first, second] = await gateRollOffers(page, 2)
    await openRollPage(page, viewport, { value: 6 }, {
      offers: [
        { threadId: 1, issueId: 10, title: 'Daredevil', issueNumber: '174', result: 1, dieSize: 6 },
        { threadId: 2, issueId: 20, title: 'Void Rivals', issueNumber: '3', result: 2, dieSize: 8 },
      ],
    })

    await page.getByTestId('main-die-3d').click()
    await first.requested
    first.release()
    const result = page.getByTestId('roll-rate-stage')
    const reroll = result.getByTestId('reroll-offer')
    await expect(result.getByTestId('comic-header-title')).toContainText('Daredevil', { timeout: 15000 })
    await reroll.evaluate(button => {
      const panel = button.closest<HTMLElement>('[data-testid="roll-rate-stage"]')
      if (!panel) throw new Error('Expected the previous result panel')
      button.addEventListener('click', () => performance.mark('reroll-click'), { capture: true, once: true })
      const observer = new MutationObserver(() => {
        if (!panel.hidden || !panel.inert) return
        performance.measure('result-hidden-and-inert', 'reroll-click')
        observer.disconnect()
      })
      observer.observe(panel, { attributes: true, attributeFilter: ['hidden', 'inert'] })
    })
    try {
      await reroll.click()
      await second.requested
      await expect(result).toHaveAttribute('inert', '')
      await expect(result).toBeHidden()
      await expect(page.getByRole('status').filter({ hasText: /^Rolling…$/ })).toBeAttached()
      const isolation = await result.evaluate((panel) => {
        const controls = [...panel.querySelectorAll<HTMLElement>('button, input, a[href], select, textarea, [tabindex]')]
        const gainedFocus = controls.some((control) => {
          control.focus()
          return control === document.activeElement
        })
        return { count: controls.length, gainedFocus, elapsed: performance.getEntriesByName('result-hidden-and-inert')[0]?.duration }
      })
      expect(isolation.count).toBeGreaterThan(0)
      expect(isolation.gainedFocus).toBe(false)
      expect(isolation.elapsed).toBeDefined()
      if (isolation.elapsed !== undefined) {
        warnWhenSlow('#7520 result-hidden-and-inert', isolation.elapsed, {
          slowMs: 150,
          annotate: (annotation) => test.info().annotations.push(annotation),
        })
      }
      await page.keyboard.press('Tab')
      expect(await result.evaluate((panel) => panel.contains(document.activeElement))).toBe(false)
    } finally {
      second.release()
    }

    await expect(result.getByTestId('comic-header-title')).toContainText('Void Rivals', { timeout: 15000 })
    await expect(result).toBeVisible()
    await expect(result).not.toHaveAttribute('inert', '')
    await reroll.focus()
    await expect(reroll).toBeFocused()
  })
}
