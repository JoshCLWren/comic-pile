/**
 * Capture rendered Night Shift A2 evidence from a built static bundle.
 *
 * Usage: node scripts/capture-night-shift-a2-evidence.mjs <before|after>
 * Output: docs/evidence/night-shift-a2/<label>/*.png plus computed-colors.json
 *
 * The page JS is intentionally aborted for the bootstrap captures so the
 * first-paint shell is measured, then allowed for the public login surface.
 */
import { mkdirSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { chromium } from '@playwright/test'

const label = process.argv[2]
if (label !== 'before' && label !== 'after') {
  throw new Error('Expected exactly one label: before or after')
}

const baseUrl = process.env.EVIDENCE_BASE_URL ?? 'http://127.0.0.1:4182'
const outputDirectory = join(process.cwd(), '..', 'docs', 'evidence', 'night-shift-a2', label)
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

const viewports = [
  { name: 'desktop-1440x900', width: 1440, height: 900 },
  { name: 'narrow-desktop-1024x768', width: 1024, height: 768 },
  { name: 'tablet-820x1180', width: 820, height: 1180 },
  { name: 'phone-390x844', width: 390, height: 844 },
  { name: 'narrow-phone-320x568', width: 320, height: 568 },
]

const publicRoutes = [
  { name: 'landing', path: '/' },
  { name: 'login', path: '/login.html' },
  { name: 'forgot-password', path: '/forgot-password.html' },
]

const browser = await chromium.launch()
const evidence = { label, baseUrl, bootstrap: {}, login: {}, public: {}, viewports }
try {
  for (const viewport of viewports) {
    const { name, width, height } = viewport
    const bootstrapPage = await browser.newPage({ viewport: { width, height } })
    await bootstrapPage.route('**/*.js', (route) => route.abort())
    await bootstrapPage.goto(`${baseUrl}/`, { waitUntil: 'domcontentloaded' })
    await bootstrapPage.locator('#bootstrap-shell').waitFor({ state: 'visible' })
    evidence.bootstrap[name] = await bootstrapPage.evaluate(() => {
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
    await bootstrapPage.screenshot({ path: join(outputDirectory, `bootstrap-${name}.png`) })
    await bootstrapPage.close()

    for (const route of publicRoutes) {
      const publicPage = await browser.newPage({ viewport: { width, height } })
      await publicPage.goto(`${baseUrl}${route.path}`, { waitUntil: 'domcontentloaded' })
      await publicPage.locator('main').waitFor({ state: 'visible' })
      await publicPage.evaluate(async () => {
        await document.fonts.ready
        await new Promise((resolve) => requestAnimationFrame(() => resolve()))
      })
      evidence.public[`${route.name}-${name}`] = await publicPage.evaluate((names) => {
        const styles = getComputedStyle(document.documentElement)
        return {
          bodyBackground: getComputedStyle(document.body).backgroundColor,
          tokens: Object.fromEntries(
            names.map((token) => [token, styles.getPropertyValue(token).trim().toLowerCase()]),
          ),
        }
      }, tokenNames)
      if (route.name === 'login') {
        evidence.login[name] = evidence.public[`${route.name}-${name}`].tokens
      }
      await publicPage.screenshot({
        path: join(outputDirectory, `${route.name}-${name}.png`),
        fullPage: true,
      })
      await publicPage.close()
    }
  }
} finally {
  await browser.close()
}

writeFileSync(join(outputDirectory, 'computed-colors.json'), `${JSON.stringify(evidence, null, 2)}\n`)
console.log(`Captured ${label} A2 evidence in ${outputDirectory}`)
