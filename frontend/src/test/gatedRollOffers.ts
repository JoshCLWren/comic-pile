import type { Page } from '@playwright/test'

// A POST cannot reach the fixture until the test observes the pending UI and
// explicitly releases that offer. Extra requests are never silently swallowed.
export async function gateRollOffers(page: Page, count = 1) {
  const gates = Array.from({ length: count }, () => {
    let arrived!: () => void, release!: () => void
    const requested = new Promise<void>(resolve => { arrived = resolve })
    const released = new Promise<void>(resolve => { release = resolve })
    return { arrived, release, requested, released }
  })
  let index = 0
  await page.route('**/api/v2/roll/offer', async route => {
    if (route.request().method() === 'POST') {
      const gate = gates[index++]
      if (!gate) throw new Error('Unexpected extra roll offer')
      gate.arrived()
      await gate.released
    }
    await route.fallback()
  })
  return gates
}
