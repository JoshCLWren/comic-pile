import type { Page } from '@playwright/test'

export async function pinDarkAppearance(page: Page): Promise<void> {
  await page.context().addInitScript(() => localStorage.setItem('comic-pile-appearance:v1', JSON.stringify({ version: 1, mode: 'dark' })))
}
export async function pinLegacyDarkAppearance(page: Page): Promise<void> {
  await page.context().addInitScript(() => { localStorage.removeItem('comic-pile-appearance:v1'); localStorage.setItem('comic-pile-theme', 'ink-gold') })
}

export async function settle(page: Page): Promise<void> {
  await page.evaluate(async () => {
    await document.fonts.ready
    await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()))
  })
}
