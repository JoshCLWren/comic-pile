import type { Locator, Page } from '@playwright/test'

// `page.clock.install()` replaces `performance`: `mark` and `measure` do
// nothing and `getEntries*` return an empty list. `now()` still follows the
// page clock, so a screen test keeps its start time on the document.
export async function startPageTimerOnClick(target: Locator, name: string) {
  await target.evaluate((element, key) => {
    element.addEventListener('click', () => {
      document.documentElement.setAttribute(`data-audit-${key}`, String(performance.now()))
    }, { capture: true, once: true })
  }, name)
}

// The page-clock time since the named click. No click gives `undefined`, so
// an assertion on the value fails.
export async function msSincePageTimer(page: Page, name: string): Promise<number | undefined> {
  return page.evaluate((key) => {
    const start = document.documentElement.getAttribute(`data-audit-${key}`)
    return start === null ? undefined : performance.now() - Number(start)
  }, name)
}
