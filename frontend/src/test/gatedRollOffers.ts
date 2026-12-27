import type { Page } from '@playwright/test'

// A POST cannot reach the fixture until the test observes the pending UI and
// explicitly releases that offer. Extra requests are never silently swallowed.
// `posts()` reports how many POSTs arrived so a test can state its exact
// offer count in its own body, not only through the throw below.
export async function gateRollOffers(page: Page, count = 1) {
  const gates = Array.from({ length: count }, () => {
    let arrived!: () => void, release!: () => void
    const requested = new Promise<void>(resolve => { arrived = resolve })
    const released = new Promise<void>(resolve => { release = resolve })
    return { arrived, release, requested, released }
  })
  let index = 0
  let posts = 0
  await page.route('**/api/v2/roll/offer', async route => {
    if (route.request().method() === 'POST') {
      posts += 1
      const gate = gates[index++]
      if (!gate) throw new Error('Unexpected extra roll offer')
      gate.arrived()
      await gate.released
    }
    await route.fallback()
  })
  return Object.assign(gates, { posts: () => posts })
}

export type RollOfferGate = Awaited<ReturnType<typeof gateRollOffers>>[number]

// Start a roll, hold its offer while the fake page clock moves `ms`, then
// release it. The page must call `page.clock.install()` before it loads, so
// in-page `performance.now()` sees the full hold and a slow runner does not
// change it. `whileHeld` runs while the offer is still pending. The clock is
// resumed after the hold so the page can process the released response.
export async function rollThroughHeldOffer(
  page: Page,
  gate: RollOfferGate,
  ms: number,
  start: () => Promise<void>,
  whileHeld?: () => Promise<void>,
) {
  try {
    await start()
    await gate.requested
    await page.clock.fastForward(ms)
    await whileHeld?.()
  } finally {
    gate.release()
    // Resume so post-response UI timers fire when the real network response arrives.
    // A fixed runFor can finish before the fallback response lands, leaving the
    // clock paused and the UI stuck waiting for timers that never fire.
    await page.clock.resume()
  }
}
