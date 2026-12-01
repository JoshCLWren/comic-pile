/**
 * Capture rendered Night Shift A1 evidence from a built static bundle.
 *
 * Usage: node scripts/capture-night-shift-a1-evidence.mjs <before|after>
 * Output: docs/evidence/night-shift-a1/<label>/*.png plus computed-colors.json
 */
import { mkdirSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { chromium } from '@playwright/test'

const label = process.argv[2]
if (label !== 'before' && label !== 'after') {
  throw new Error('Expected exactly one label: before or after')
}

const baseUrl = process.env.EVIDENCE_BASE_URL ?? 'http://127.0.0.1:4181'
const outputDirectory = join(process.cwd(), '..', 'docs', 'evidence', 'night-shift-a1', label)
mkdirSync(outputDirectory, { recursive: true })

const tokenNames = [
  '--theme-bg-page',
  '--theme-bg-nav',
  '--theme-bg-panel',
  '--theme-bg-hover',
  '--theme-border',
  '--theme-text-primary',
  '--theme-text-muted',
  '--theme-comic-accent',
  '--theme-continuity-accent',
  '--theme-primary-action',
  '--theme-primary-action-text',
  '--die-light',
  '--die-dark',
  '--die-edge',
]

const browser = await chromium.launch()
const evidence = { label, baseUrl, bootstrap: {}, routes: {} }
try {
  const bootstrapPage = await browser.newPage({ viewport: { width: 1280, height: 900 } })
  await bootstrapPage.route('**/*.js', (route) => route.abort())
  await bootstrapPage.goto(`${baseUrl}/`, { waitUntil: 'domcontentloaded' })
  await bootstrapPage.locator('#bootstrap-shell').waitFor({ state: 'visible' })
  evidence.bootstrap = await bootstrapPage.evaluate(() => {
    const style = (selector) => getComputedStyle(document.querySelector(selector))
    const shell = style('#bootstrap-shell')
    const mark = style('.bootstrap-shell__mark')
    const nav = style('.bootstrap-shell__nav')
    return {
      shellBackground: shell.backgroundColor,
      shellText: shell.color,
      markBackground: mark.backgroundColor,
      markBorder: mark.borderTopColor,
      navBackground: nav.backgroundColor,
      navBorder: nav.borderTopColor,
    }
  })
  await bootstrapPage.screenshot({ path: join(outputDirectory, 'bootstrap-desktop.png') })
  await bootstrapPage.setViewportSize({ width: 390, height: 844 })
  await bootstrapPage.screenshot({ path: join(outputDirectory, 'bootstrap-mobile.png') })
  await bootstrapPage.close()

  for (const [name, viewport] of [
    ['desktop', { width: 1280, height: 900 }],
    ['mobile', { width: 390, height: 844 }],
  ]) {
    const page = await browser.newPage({ viewport })
    await page.goto(`${baseUrl}/login.html`, { waitUntil: 'domcontentloaded' })
    await page.locator('main').waitFor({ state: 'visible' })
    await page.evaluate(async () => {
      await document.fonts.ready
      await new Promise((resolve) => requestAnimationFrame(() => resolve()))
    })
    evidence.routes[name] = await page.evaluate((names) => {
      const styles = getComputedStyle(document.documentElement)
      return Object.fromEntries(
        names.map((token) => [token, styles.getPropertyValue(token).trim().toLowerCase()]),
      )
    }, tokenNames)
    await page.screenshot({ path: join(outputDirectory, `login-${name}.png`), fullPage: true })
    await page.close()
  }
} finally {
  await browser.close()
}

writeFileSync(join(outputDirectory, 'computed-colors.json'), `${JSON.stringify(evidence, null, 2)}\n`)
console.log(`Captured ${label} evidence in ${outputDirectory}`)
